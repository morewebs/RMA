//! One turn of Antigravity's stream, as the driver tells it.
//!
//! Every step has an index, a type and a state: `ACTIVE` as it begins and
//! `DONE` or `ERROR` as it ends. Text steps carry `text_delta`, tools carry
//! `tool_info` (name, parameters, output, error) and subagents carry
//! `subagent_info`. The closing `result` repeats the text of all steps, adds
//! up the tokens of all model calls, and lists in `denied_actions` what print
//! mode refused because it cannot ask (seen live on agy 1.6.4).

use std::collections::HashSet;

use openremote_core::TurnOutcome;
use openremote_harness::DriverEvent;
use serde_json::{Value, json};

pub(crate) struct Turn {
    /// Step indexes can start over, so a call's id names its turn too.
    id: String,
    /// The text step in progress.
    text: String,
    /// All text that was told, as `result.response` repeats it.
    told: String,
    started: HashSet<u64>,
    /// Subagents at work. They start in a moment and report back much later.
    agents: Vec<String>,
    reports: usize,
    thinking: u64,
    context: Option<u64>,
    /// The last thing that happened was a tool, not words.
    ends_on_tool: bool,
    /// A compaction checkpoint ran during this turn.
    compacted: bool,
}

fn word<'a>(value: &'a Value, path: &str) -> Option<&'a str> {
    value.pointer(path).and_then(Value::as_str)
}

impl Turn {
    pub(crate) fn new(id: String) -> Self {
        Self {
            id,
            text: String::new(),
            told: String::new(),
            started: HashSet::new(),
            agents: Vec::new(),
            reports: 0,
            thinking: 0,
            context: None,
            ends_on_tool: false,
            compacted: false,
        }
    }

    pub(crate) fn step(&mut self, step: &Value) -> Vec<DriverEvent> {
        let mut events = Vec::new();
        let over = matches!(word(step, "/state"), Some("DONE" | "ERROR"));
        if let Some(delta) = word(step, "/text_delta") {
            self.text.push_str(delta);
            self.ends_on_tool = false;
            events.push(DriverEvent::TextDelta {
                text: delta.to_string(),
            });
        }
        match word(step, "/step_type") {
            Some("agent_response") if over => {
                events.extend(self.finish_text());
                events.extend(self.spent(step.get("usage")));
            }
            Some("subagent") => events.extend(self.subagents(step, over)),
            // How a subagent's report comes in. It does not say whose it is.
            Some("system_message") if over && !self.agents.is_empty() => {
                self.reports += 1;
                if self.reports >= self.agents.len() {
                    events.extend(self.agents_done());
                }
            }
            Some("checkpoint") if over => {
                self.compacted = true;
                self.ends_on_tool = false;
            }
            _ if step.get("tool_name").is_some() || step.get("tool_info").is_some() => {
                events.extend(self.tool(step, over));
            }
            _ => {}
        }
        events
    }

    fn finish_text(&mut self) -> Option<DriverEvent> {
        let text = std::mem::take(&mut self.text);
        self.told.push_str(&text);
        let text = text.trim();
        (!text.is_empty()).then(|| DriverEvent::AssistantText {
            text: text.to_string(),
        })
    }

    /// The figures of one model call.
    fn spent(&mut self, usage: Option<&Value>) -> Vec<DriverEvent> {
        let mut events = Vec::new();
        let field = |name: &str| {
            usage
                .and_then(|usage| usage.get(name))
                .and_then(Value::as_u64)
                .unwrap_or(0)
        };
        let used = field("input_tokens") + field("cache_read_tokens");
        if used > 0 {
            self.context = Some(used);
            events.push(DriverEvent::ContextUsed { used, window: None });
        }
        let thinking = field("thinking_tokens");
        if thinking > 0 {
            self.thinking += thinking;
            events.push(DriverEvent::ThinkingTokens {
                tokens: self.thinking,
            });
        }
        events
    }

    fn tool(&mut self, step: &Value, over: bool) -> Vec<DriverEvent> {
        let Some(index) = step.get("step_index").and_then(Value::as_u64) else {
            return Vec::new();
        };
        let name = word(step, "/tool_name")
            .or_else(|| word(step, "/tool_info/name"))
            .unwrap_or("tool")
            .to_string();
        let tool_use_id = format!("{}-{index}", self.id);
        let mut events = Vec::new();
        self.ends_on_tool = true;
        if self.started.insert(index) {
            events.push(DriverEvent::ToolStarted {
                tool_use_id: tool_use_id.clone(),
                name: name.clone(),
                input: tool_input(step.pointer("/tool_info/parameters")),
                parent_call_id: None,
            });
        }
        if over {
            let error = word(step, "/tool_info/error/message").or_else(|| word(step, "/error"));
            let text = error.or_else(|| word(step, "/tool_info/output"));
            events.push(DriverEvent::ToolResult {
                tool_use_id,
                name,
                text: text.unwrap_or_default().to_string(),
                is_error: error.is_some() || word(step, "/state") == Some("ERROR"),
                images: Vec::new(),
                parent_call_id: None,
            });
        }
        events
    }

    /// The step is over as soon as the subagents have started. Each stays at
    /// work in the chat until they have reported.
    fn subagents(&mut self, step: &Value, over: bool) -> Vec<DriverEvent> {
        let Some(index) = step.get("step_index").and_then(Value::as_u64) else {
            return Vec::new();
        };
        self.ends_on_tool = true;
        let mut events = Vec::new();
        if self.started.insert(index) {
            let none = Vec::new();
            let agents = step
                .pointer("/subagent_info/subagents")
                .and_then(Value::as_array)
                .unwrap_or(&none);
            for (nth, agent) in agents.iter().enumerate() {
                let tool_use_id = format!("{}-{index}-{nth}", self.id);
                let mut input = json!({});
                for (name, from) in [
                    ("description", "/role"),
                    ("subagent_type", "/type_name"),
                    ("prompt", "/initial_prompt"),
                ] {
                    if let Some(said) = word(agent, from).filter(|said| !said.is_empty()) {
                        input[name] = json!(said);
                    }
                }
                self.agents.push(tool_use_id.clone());
                events.push(DriverEvent::ToolStarted {
                    tool_use_id,
                    name: AGENT.into(),
                    input,
                    parent_call_id: None,
                });
            }
        }
        if over && word(step, "/state") == Some("ERROR") {
            let ours = format!("{}-{index}-", self.id);
            let error = word(step, "/subagent_info/error/message")
                .or_else(|| word(step, "/error"))
                .unwrap_or("It could not be started.");
            let (failed, rest) = std::mem::take(&mut self.agents)
                .into_iter()
                .partition(|id| id.starts_with(&ours));
            self.agents = rest;
            events.extend(agent_results(failed, error, true));
        }
        events
    }

    fn agents_done(&mut self) -> Vec<DriverEvent> {
        self.reports = 0;
        agent_results(std::mem::take(&mut self.agents), "", false)
    }

    pub(crate) fn result(&mut self, result: &Value) -> Vec<DriverEvent> {
        let status = word(result, "/status").unwrap_or("FAILURE").to_string();
        let mut events = Vec::new();
        // The response is all of the text again. What no step told is new.
        let response = word(result, "/response").unwrap_or_default();
        let new = if self.told.trim().is_empty() {
            self.text.clear();
            response.to_string()
        } else {
            let unfinished = std::mem::take(&mut self.text);
            match response.trim_end().strip_prefix(self.told.trim_end()) {
                Some(rest) => rest.to_string(),
                None => unfinished,
            }
        };
        if !new.trim().is_empty() {
            self.ends_on_tool = false;
            events.push(DriverEvent::AssistantText {
                text: new.trim().to_string(),
            });
        } else if self.compacted && self.told.trim().is_empty() && status == "SUCCESS" {
            self.ends_on_tool = false;
            events.push(DriverEvent::AssistantText {
                text: "Conversation compacted.".to_string(),
            });
        }
        events.extend(self.agents_done());
        // Its usage is the sum of the turn's calls, each of which read the
        // whole conversation again: no measure of what is in the context.
        if self.context.is_none() {
            let usage = result.get("usage");
            if let Some(used) = openremote_harness::anthropic_wire::context_used(usage) {
                events.push(DriverEvent::ContextUsed { used, window: None });
            }
        }
        let denied = denied(result);
        let stopped = !denied.is_empty() && self.ends_on_tool;
        let coarse = if status == "SUCCESS" && !stopped {
            TurnOutcome::Completed
        } else {
            TurnOutcome::Failed
        };
        let error = word(result, "/error")
            .or_else(|| word(result, "/error/message"))
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        let refused = (!denied.is_empty()).then(|| {
            let then = if stopped {
                "so it stopped there"
            } else {
                "so that part was not done"
            };
            format!(
                "Antigravity needed permission for {}. It cannot ask for it from RMA, {then}. \
                 To let it go on, set this chat's permissions to Auto or Bypass permissions, \
                 then send \"continue\".",
                denied.join(", ")
            )
        });
        events.push(DriverEvent::TurnCompleted {
            subtype: status,
            coarse,
            is_error: coarse == TurnOutcome::Failed,
            error_message: error.or(refused),
        });
        events
    }
}

/// The name the console knows a subagent's card by.
const AGENT: &str = "Agent";

fn agent_results(ids: Vec<String>, text: &str, is_error: bool) -> Vec<DriverEvent> {
    ids.into_iter()
        .map(|tool_use_id| DriverEvent::ToolResult {
            tool_use_id,
            name: AGENT.into(),
            text: text.to_string(),
            is_error,
            images: Vec::new(),
            parent_call_id: None,
        })
        .collect()
}

/// What was refused, each once, in Antigravity's own words.
fn denied(result: &Value) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let actions = result.get("denied_actions").and_then(Value::as_array);
    for action in actions.into_iter().flatten() {
        let name = word(action, "/display_name")
            .filter(|name| !name.is_empty())
            .or_else(|| word(action, "/action"))
            .unwrap_or("a tool");
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// A tool's parameters under the names the console reads.
fn tool_input(parameters: Option<&Value>) -> Value {
    let Some(Value::Object(parameters)) = parameters else {
        return json!({});
    };
    let mut input = serde_json::Map::new();
    for (name, value) in parameters {
        let known = match name.as_str() {
            "CommandLine" => "command",
            "Path" | "AbsolutePath" => "file_path",
            "DirectoryPath" => "path",
            "Query" => "query",
            "Pattern" => "pattern",
            "Url" => "url",
            other => other,
        };
        input.insert(known.to_string(), value.clone());
    }
    Value::Object(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(index: u64, state: &str, kind: &str, more: Value) -> Value {
        let mut step = json!({"step_index": index, "state": state, "step_type": kind});
        for (name, value) in more.as_object().unwrap() {
            step[name] = value.clone();
        }
        step
    }

    fn short(events: Vec<DriverEvent>) -> Vec<String> {
        events
            .into_iter()
            .map(|event| match event {
                DriverEvent::TextDelta { text } => format!("+{text}"),
                DriverEvent::AssistantText { text } => format!("says {text}"),
                DriverEvent::ToolStarted {
                    tool_use_id,
                    name,
                    input,
                    ..
                } => format!("{tool_use_id} {name} {input}"),
                DriverEvent::ToolResult {
                    tool_use_id,
                    text,
                    is_error,
                    ..
                } => format!("{tool_use_id} -> {text} {is_error}"),
                DriverEvent::ContextUsed { used, .. } => format!("context {used}"),
                DriverEvent::ThinkingTokens { tokens } => format!("thought {tokens}"),
                DriverEvent::TurnCompleted {
                    subtype,
                    coarse,
                    error_message,
                    ..
                } => format!("{subtype} {coarse:?} {}", error_message.unwrap_or_default()),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_work_shows_as_it_happens_and_each_text_once() {
        let mut turn = Turn::new("t".into());
        let mut told = Vec::new();
        for step in [
            step(0, "DONE", "user_input", json!({})),
            step(
                1,
                "ACTIVE",
                "agent_response",
                json!({"text_delta": "I will look."}),
            ),
            step(
                1,
                "DONE",
                "agent_response",
                json!({"text_delta": "\n", "usage":
                {"input_tokens": 100, "cache_read_tokens": 0, "thinking_tokens": 7}}),
            ),
            step(
                2,
                "ACTIVE",
                "tool",
                json!({"tool_name": "run_command", "tool_info":
                {"name": "run_command", "parameters": {"CommandLine": "ls"}}}),
            ),
            step(
                2,
                "DONE",
                "tool",
                json!({"tool_name": "run_command", "tool_info":
                {"name": "run_command", "parameters": {"CommandLine": "ls"}, "output": "a.txt"}}),
            ),
            step(
                3,
                "ERROR",
                "tool",
                json!({"tool_name": "read_file", "tool_info":
                {"name": "read_file", "parameters": {"Path": "b.txt"},
                 "error": {"type": "TOOL_ERROR", "message": "file does not exist"}}}),
            ),
            step(
                4,
                "ACTIVE",
                "agent_response",
                json!({"text_delta": "Done."}),
            ),
            step(
                4,
                "DONE",
                "agent_response",
                json!({"text_delta": "\n", "usage":
                {"input_tokens": 20, "cache_read_tokens": 100, "thinking_tokens": 3}}),
            ),
        ] {
            told.extend(turn.step(&step));
        }
        told.extend(turn.result(&json!({"status": "SUCCESS",
            "response": "I will look.\nDone.\n",
            "usage": {"input_tokens": 120, "cache_read_tokens": 100}})));
        assert_eq!(
            short(told),
            [
                "+I will look.",
                "+\n",
                "says I will look.",
                "context 100",
                "thought 7",
                r#"t-2 run_command {"command":"ls"}"#,
                "t-2 -> a.txt false",
                r#"t-3 read_file {"file_path":"b.txt"}"#,
                "t-3 -> file does not exist true",
                "+Done.",
                "+\n",
                "says Done.",
                "context 120",
                "thought 10",
                "SUCCESS Completed ",
            ]
        );
    }

    #[test]
    fn a_refused_command_does_not_pass_for_a_finished_turn() {
        let refused = |text: Option<&str>| {
            let mut turn = Turn::new("t".into());
            turn.step(&step(
                1,
                "DONE",
                "tool",
                json!({"tool_name": "run_command", "tool_info": {"name": "run_command"}}),
            ));
            if let Some(text) = text {
                turn.step(&step(
                    2,
                    "DONE",
                    "agent_response",
                    json!({"text_delta": text}),
                ));
            }
            let end = turn.result(&json!({"status": "SUCCESS",
                "response": text.unwrap_or_default(),
                "denied_actions": [{"action": "command", "display_name": "Bash"},
                                   {"action": "command", "display_name": "Bash"}]}));
            short(end).join("|")
        };
        let stopped = refused(None);
        assert!(stopped.starts_with("SUCCESS Failed Antigravity needed permission for Bash."));
        assert!(stopped.contains("it stopped there"), "{stopped}");
        let went_on = refused(Some("The rest is done."));
        assert!(went_on.starts_with("SUCCESS Completed "), "{went_on}");
        assert!(went_on.contains("that part was not done"), "{went_on}");
    }

    #[test]
    fn subagents_are_at_work_until_they_report() {
        let mut turn = Turn::new("t".into());
        let agents = json!({"tool_name": "invoke_subagent", "subagent_info": {"subagents": [
            {"type_name": "research", "role": "Reader", "initial_prompt": "Read a"},
            {"type_name": "research", "role": "Writer", "initial_prompt": "Write b"}]}});
        let begun = turn.step(&step(2, "ACTIVE", "subagent", agents.clone()));
        assert_eq!(
            short(begun),
            [
                r#"t-2-0 Agent {"description":"Reader","prompt":"Read a","subagent_type":"research"}"#,
                r#"t-2-1 Agent {"description":"Writer","prompt":"Write b","subagent_type":"research"}"#,
            ]
        );
        assert!(turn.step(&step(2, "DONE", "subagent", agents)).is_empty());
        let report = || step(3, "DONE", "system_message", json!({}));
        assert!(turn.step(&report()).is_empty());
        assert_eq!(
            short(turn.step(&report())),
            ["t-2-0 ->  false", "t-2-1 ->  false"]
        );
        assert!(turn.step(&report()).is_empty());
    }

    #[test]
    fn an_older_antigravity_says_it_all_in_the_result() {
        let mut turn = Turn::new("t".into());
        turn.step(&step(
            1,
            "ACTIVE",
            "agent_response",
            json!({"text_delta": "work"}),
        ));
        let end = turn.result(&json!({"status": "SUCCESS", "response": "done: it\n",
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 2}}));
        assert_eq!(
            short(end),
            ["says done: it", "context 12", "SUCCESS Completed "]
        );
    }

    #[test]
    fn compact_checkpoint_without_reply_reports_compacted() {
        let mut turn = Turn::new("t".into());
        assert!(
            turn.step(&step(
                7,
                "DONE",
                "checkpoint",
                json!({"duration_seconds": 5.9, "usage": {"input_tokens": 25985, "output_tokens": 1323}})
            ))
            .is_empty()
        );
        let end = turn.result(&json!({"status": "SUCCESS", "response": ""}));
        assert_eq!(
            short(end),
            ["says Conversation compacted.", "SUCCESS Completed "]
        );
    }
}
