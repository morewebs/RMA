//! Fits a Responses request to what a ChatGPT plan accepts, and undoes the
//! change on the way back. The limits are OpenAI's, listed under "Preview
//! limitations" in the Sign in with ChatGPT documentation.

use serde_json::{Value, json};

use super::messages_to_responses::whole_event;
use super::responses_to_chat::refuse_stored_state;
use super::{Reply, SseEvent, ToolNames, Translated, Translator, UpstreamError, WireError, agents};

/// The group for tools the App sent on their own. The plan only takes function
/// and custom tools inside a namespace.
const GROUP: &str = "client";

/// Codex's group of subagent tools, and its name on the plan. OpenAI reserves
/// Codex's name for tools whose text it seals, and refuses any other schema
/// under it. See [`agents`].
const CODEX_AGENTS: &str = "collaboration";
const PLAN_AGENTS: &str = "subagents";

/// Hints and limits the plan refuses. None of them changes what is asked.
const NOT_ACCEPTED: [&str; 16] = [
    "background",
    "conversation",
    "max_output_tokens",
    "max_tool_calls",
    "metadata",
    "moderation",
    "multi_agent",
    "previous_response_id",
    "prompt",
    "prompt_cache_retention",
    "safety_identifier",
    "temperature",
    "top_logprobs",
    "top_p",
    "truncation",
    "user",
];

/// `body` is a Responses request, from the App itself or from
/// [`super::messages_to_responses::request`].
pub fn prepare(mut body: Value) -> Result<Translated, WireError> {
    refuse_stored_state(&body)?;
    agents::open_request(&mut body);
    rename_agents(&mut body);
    let reply = Reply::new(&body, ToolNames::default());
    let Some(fields) = body.as_object_mut() else {
        return Err(WireError::invalid("The request is not a JSON object."));
    };
    for field in NOT_ACCEPTED {
        fields.remove(field);
    }
    // Fast mode. The plan has no other tier to choose.
    if fields
        .get("service_tier")
        .is_some_and(|tier| tier != "priority")
    {
        fields.remove("service_tier");
    }
    fields.insert("store".into(), json!(false));
    fields.insert("stream".into(), json!(true));

    if let Some(text) = body["input"].as_str() {
        body["input"] = json!([{"role":"user","content":text}]);
    }
    let input = body["input"]
        .as_array_mut()
        .ok_or_else(|| WireError::invalid("The request has no input."))?;
    for item in input {
        if item["role"] == "system" {
            item["role"] = json!("developer");
        }
        if is_call(item) && item["namespace"].is_null() {
            item["namespace"] = json!(GROUP);
        }
        for field in ["content", "output"] {
            for part in item[field].as_array().into_iter().flatten() {
                if matches!(part["type"].as_str(), Some("input_audio" | "input_video")) {
                    return Err(WireError::invalid(
                        "A ChatGPT plan does not accept audio or video.",
                    ));
                }
            }
        }
    }
    group_tools(&mut body)?;
    Ok(Translated { body, reply })
}

/// Everywhere a request names the group: its tools, the calls so far and the
/// chosen tool.
fn rename_agents(body: &mut Value) {
    fn rename(value: &mut Value, field: &str) {
        if value[field] == CODEX_AGENTS {
            value[field] = json!(PLAN_AGENTS);
        }
    }
    fn groups(holder: &mut Value) {
        let tools = holder.get_mut("tools").and_then(Value::as_array_mut);
        for tool in tools.into_iter().flatten() {
            if tool["type"] == "namespace" {
                rename(tool, "name");
            }
        }
    }
    groups(body);
    let input = body.get_mut("input").and_then(Value::as_array_mut);
    for item in input.into_iter().flatten() {
        groups(item);
        if is_call(item) {
            rename(item, "namespace");
        }
    }
    if let Some(choice) = body.get_mut("tool_choice").filter(|c| c.is_object()) {
        rename(choice, "namespace");
    }
}

fn is_call(item: &Value) -> bool {
    matches!(
        item["type"].as_str(),
        Some("function_call" | "custom_tool_call")
    )
}

fn group_tools(body: &mut Value) -> Result<(), WireError> {
    let mut alone = Vec::new();
    let mut rest = Vec::new();
    for tool in body["tools"].as_array().into_iter().flatten() {
        match tool["type"].as_str().unwrap_or("unknown") {
            "function" | "custom" => alone.push(tool.clone()),
            "namespace" | "web_search" | "web_search_preview" => rest.push(tool.clone()),
            kind => {
                let name = tool["name"].as_str().unwrap_or(kind);
                return Err(WireError::tool(name, kind));
            }
        }
    }
    let choice = &body["tool_choice"];
    match choice["type"].as_str() {
        None | Some("web_search" | "web_search_preview") => {}
        // A tool inside a namespace cannot be named here, so it is offered alone.
        Some("function" | "custom") => {
            let named = |tool: &Value| tool["name"] == choice["name"];
            let space = choice["namespace"].as_str();
            let grouped = rest
                .iter()
                .filter(|group| space.is_none_or(|space| group["name"] == space))
                .find_map(|group| {
                    let tool = group["tools"].as_array()?.iter().find(|t| named(t))?;
                    let mut group = group.clone();
                    group["tools"] = json!([tool]);
                    Some(group)
                });
            alone.retain(|tool| space.is_none() && named(tool));
            rest = if alone.is_empty() {
                vec![grouped.ok_or_else(|| {
                    WireError::invalid("The chosen tool is not among the request's tools.")
                })?]
            } else {
                Vec::new()
            };
            body["tool_choice"] = json!("required");
        }
        Some(_) => return Err(WireError::invalid("The tool choice is not supported.")),
    }
    if !alone.is_empty() {
        match rest.iter_mut().find(|group| group["name"] == GROUP) {
            Some(group) => {
                if let Some(tools) = group["tools"].as_array_mut() {
                    tools.append(&mut alone);
                }
            }
            None => rest.insert(
                0,
                json!({"type":"namespace","name":GROUP,
                    "description":"Tools executed by the client.","tools":alone}),
            ),
        }
    }
    if !rest.is_empty() {
        body["tools"] = json!(rest);
    }
    Ok(())
}

/// The plan's refusal, as the status and body for an App that speaks Responses.
pub fn error(status: u16, body: &[u8]) -> (u16, Value) {
    let error = UpstreamError::parse(status, body);
    (error.status, error.responses())
}

/// For an App that speaks Responses itself: passes the plan's events on with
/// the App's own tool names.
#[derive(Default)]
pub struct Stream {
    ended: bool,
}

impl Stream {
    pub fn new() -> Self {
        Self::default()
    }
}

fn restore(item: &mut Value) {
    agents::open_call(item);
    if is_call(item) && item["namespace"] == PLAN_AGENTS {
        item["namespace"] = json!(CODEX_AGENTS);
    }
    if is_call(item) && item["namespace"] == GROUP {
        if let Some(fields) = item.as_object_mut() {
            fields.remove("namespace");
        }
    }
}

impl Translator for Stream {
    fn push(&mut self, event: SseEvent) -> Vec<SseEvent> {
        if self.ended || event.is_done() || event.data.trim().is_empty() {
            return Vec::new();
        }
        let Some(mut value) = event.json() else {
            return self.fail(&UpstreamError::unreadable());
        };
        match value["type"].as_str().unwrap_or_default() {
            "response.completed" | "response.incomplete" => self.ended = true,
            "response.failed" | "error" => return self.fail(&UpstreamError::event(&value)),
            _ => {}
        }
        if value["item"].is_object() {
            restore(&mut value["item"]);
        }
        let output = value
            .pointer_mut("/response/output")
            .and_then(Value::as_array_mut);
        for item in output.into_iter().flatten() {
            restore(item);
        }
        vec![SseEvent::typed(&value)]
    }

    fn finish(&mut self) -> Vec<SseEvent> {
        if self.ended {
            return Vec::new();
        }
        self.fail(&UpstreamError::cut_off())
    }

    fn whole(&mut self, body: Value) -> Vec<SseEvent> {
        self.push(SseEvent::typed(&whole_event(body)))
    }
}

impl Stream {
    fn fail(&mut self, error: &UpstreamError) -> Vec<SseEvent> {
        self.ended = true;
        vec![SseEvent::typed(
            &json!({"type":"response.failed","response":{
            "id":super::new_id("resp_"),"object":"response","status":"failed","output":[],
            "error":{"code":error.code,"message":error.message}}}),
        )]
    }
}
