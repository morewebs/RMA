//! Antigravity's side of ACP, as agy 1.6.3 speaks it.
//!
//! Beyond the standard it names tools in a `name` field, wraps every MCP call
//! in one tool of its own, and asks the user through a form.

use openremote_harness::question::invalid;
use openremote_harness::{DriverError, DriverEvent};
use serde_json::{Map, Value, json};

use super::{
    Step, Turn, allow, approval, is_transcript, other_session, picked, prompt_outcome, question,
    str_at,
};
use crate::protocol::{SessionStreamState, result_response_frame};

pub(crate) const ELICIT_METHOD: &str = "elicitation/create";

/// A tool as the console and plugins name it.
fn tool(name: &str, call: &Value) -> (String, Value) {
    let input = call
        .get("rawInput")
        .filter(|input| !input.is_null())
        .or_else(|| call.get("args"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    if name == "call_mcp_tool" {
        if let (Some(server), Some(tool)) =
            (str_at(&input, "/ServerName"), str_at(&input, "/ToolName"))
        {
            let name = format!("mcp__{server}__{tool}");
            let arguments = input.get("Arguments").cloned();
            return (name, arguments.unwrap_or_else(|| json!({})));
        }
    }
    (name.to_string(), input)
}

pub(crate) struct AgyStream {
    label: String,
    state: SessionStreamState,
}

impl AgyStream {
    pub fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            state: SessionStreamState::default(),
        }
    }

    pub fn on_prompt_response(&mut self, frame: &Value) -> Vec<DriverEvent> {
        self.state.on_turn_finished();
        let mut events = prompt_outcome(&self.label, frame);
        // This adds up the turn's calls. `usage_update` has the real size.
        events.retain(|event| !matches!(event, DriverEvent::ContextUsed { .. }));
        events
    }

    pub fn on_notification(
        &mut self,
        method: &str,
        params: &Value,
        session: Option<&str>,
        turn: Turn,
    ) -> Vec<DriverEvent> {
        if method != "session/update"
            || other_session(params, session)
            || (!turn.prompting && is_transcript(params))
        {
            return Vec::new();
        }
        let update = &params["update"];
        let name = str_at(update, "/name")
            .filter(|_| matches!(str_at(update, "/sessionUpdate"), Some(kind) if kind.starts_with("tool_call")));
        let Some(name) = name else {
            return self.state.on_session_update(params, None);
        };
        let (name, input) = tool(name, update);
        let mut plain = update.clone();
        plain["title"] = json!(name);
        plain["rawInput"] = input;
        self.state
            .on_session_update(&json!({ "update": plain }), None)
    }

    pub fn on_request(
        &mut self,
        id: &Value,
        method: &str,
        frame: &Value,
        session: Option<&str>,
        allowed_tools: &[String],
    ) -> Step {
        let params = frame.get("params").unwrap_or(&Value::Null);
        if !matches!(method, "session/request_permission" | ELICIT_METHOD) {
            return Step::unsupported(id, method);
        }
        if other_session(params, session) {
            return Step::wrong_session(id);
        }
        if method == ELICIT_METHOD {
            let asked = fields(params).and_then(|fields| {
                let questions = fields.iter().map(Field::question).collect();
                question(id, frame, questions)
            });
            return match asked {
                Some(approval) => Step::event(DriverEvent::ApprovalRequested { approval }),
                None => Step {
                    events: vec![DriverEvent::Note {
                        text: format!(
                            "{} asked for something this chat can't show, so it was told there is no answer.",
                            self.label
                        ),
                    }],
                    reply: Some(result_response_frame(
                        id.clone(),
                        json!({ "action": "cancel" }),
                    )),
                },
            };
        }
        let call = &params["toolCall"];
        let own_name = str_at(call, "/name");
        let (name, input) = tool(own_name.or(str_at(call, "/kind")).unwrap_or("tool"), call);
        if own_name == Some("call_mcp_tool") && allowed_tools.contains(&name) {
            if let Some(step) = allow(id, params) {
                return step;
            }
        }
        approval(id, frame, name, input).map_or_else(
            || Step::wrong_session(id),
            |approval| Step::event(DriverEvent::ApprovalRequested { approval }),
        )
    }
}

/// One question of a form.
struct Field {
    key: String,
    question: String,
    /// The value each option stands for, with its label and description.
    options: Vec<(Value, String, String)>,
    many: bool,
    number: bool,
    /// Where an answer in the user's own words goes.
    other: Option<String>,
}

impl Field {
    fn question(&self) -> Value {
        let options: Vec<Value> = self
            .options
            .iter()
            .map(|(_, label, description)| json!({ "label": label, "description": description }))
            .collect();
        json!({ "question": self.question, "options": options, "multiSelect": self.many })
    }

    fn fill(
        &self,
        labels: Vec<String>,
        content: &mut Map<String, Value>,
    ) -> Result<(), DriverError> {
        let (mut chosen, mut words) = (Vec::new(), Vec::new());
        for label in labels {
            match self.options.iter().find(|(_, title, _)| *title == label) {
                Some((value, _, _)) => chosen.push(value.clone()),
                None => words.push(label),
            }
        }
        if !words.is_empty() {
            let words = words.join(", ");
            if let Some(other) = &self.other {
                content.insert(other.clone(), json!(words));
            } else if !self.options.is_empty() || self.many {
                return Err(invalid());
            } else if self.number {
                let number: serde_json::Number = words.trim().parse().map_err(|_| {
                    DriverError::Harness(format!("\"{}\" needs a number.", self.question))
                })?;
                chosen.push(Value::Number(number));
            } else {
                chosen.push(json!(words));
            }
        }
        if self.many {
            if !chosen.is_empty() {
                content.insert(self.key.clone(), Value::Array(chosen));
            }
        } else if chosen.len() > 1 {
            return Err(invalid());
        } else if let Some(value) = chosen.pop() {
            content.insert(self.key.clone(), value);
        }
        Ok(())
    }
}

/// The questions of a form in its own order (`q2` before `q10`), or `None`
/// when one of them is of a kind the console cannot ask.
fn fields(params: &Value) -> Option<Vec<Field>> {
    let properties = params
        .pointer("/requestedSchema/properties")
        .and_then(Value::as_object)?;
    let message = str_at(params, "/message").unwrap_or("Choose an answer");
    let mut keys: Vec<&String> = properties
        .keys()
        .filter(|key| {
            !key.strip_suffix("_other")
                .is_some_and(|base| properties.contains_key(base))
        })
        .collect();
    keys.sort_by_key(|key| (key.len(), *key));
    keys.into_iter()
        .map(|key| {
            let schema = &properties[key];
            let kind = str_at(schema, "/type")?;
            let many = kind == "array";
            let mut options = options(if many { &schema["items"] } else { schema });
            match kind {
                "array" if options.is_empty() => return None,
                "boolean" => {
                    options = vec![
                        (json!(true), "Yes".into(), String::new()),
                        (json!(false), "No".into(), String::new()),
                    ];
                }
                "string" | "number" | "integer" | "array" => {}
                _ => return None,
            }
            let other = format!("{key}_other");
            Some(Field {
                key: key.clone(),
                question: str_at(schema, "/title")
                    .or(str_at(schema, "/description"))
                    .unwrap_or(message)
                    .to_string(),
                options,
                many,
                number: matches!(kind, "number" | "integer"),
                other: properties.contains_key(&other).then_some(other),
            })
        })
        .collect::<Option<Vec<_>>>()
        .filter(|fields| !fields.is_empty())
}

fn options(schema: &Value) -> Vec<(Value, String, String)> {
    let described = ["oneOf", "anyOf"]
        .iter()
        .find_map(|key| schema.get(key)?.as_array());
    if let Some(described) = described {
        return described
            .iter()
            .filter_map(|option| {
                let value = option.get("const")?;
                Some((
                    value.clone(),
                    str_at(option, "/title").map_or_else(|| label_of(value), String::from),
                    str_at(option, "/description")
                        .unwrap_or_default()
                        .to_string(),
                ))
            })
            .collect();
    }
    schema["enum"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|value| (value.clone(), label_of(value), String::new()))
        .collect()
}

fn label_of(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), String::from)
}

pub(super) fn elicitation_result(choice: &str, request: &Value) -> Result<Value, DriverError> {
    let fields = request.get("params").and_then(fields).ok_or_else(invalid)?;
    let Some(picked) = picked(choice, fields.len())? else {
        return Ok(json!({ "action": "decline" }));
    };
    let mut content = Map::new();
    for (field, labels) in fields.iter().zip(picked) {
        field.fill(labels, &mut content)?;
    }
    Ok(json!({ "action": "accept", "content": content }))
}
