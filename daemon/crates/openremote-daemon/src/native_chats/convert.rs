//! Another App's log records as the steps RMA's own chats are made of.
//!
//! The view of an outside chat and the chat it becomes when it is continued
//! both come from here, so they show the same thing. Hidden instructions and
//! reasoning are left out. Anything else that cannot be shown leaves a note.
use super::provider::{AppKind, display_text, turn_open};
use openremote_core::TurnOutcome;
use openremote_harness::anthropic_wire::{content_images, content_text};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const MAX_OUTPUT: usize = 64 * 1024;
const MAX_WORDS: usize = 512 * 1024;
pub(super) const COMPACTED: &str = "This session was compacted before this message.";
const UNREADABLE: &str = "One record here could not be read. The original App may still show it.";

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Picture {
    /// The bytes in base64, as the log has them.
    Data(String),
    /// A file the message named.
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Step {
    User {
        text: String,
        images: Vec<Picture>,
    },
    Assistant {
        text: String,
    },
    Started {
        call: String,
        name: String,
        input: Value,
    },
    Finished {
        call: String,
        /// None where the log names the tool only at its start.
        name: Option<String>,
        output: String,
        is_error: bool,
        images: Vec<Picture>,
    },
    Note(String),
    Ended(TurnOutcome),
}

/// Reads one log's records in order.
pub(super) struct Converter {
    app: AppKind,
    /// Codex logs of this kind hold each finished item once, whole.
    paginated: bool,
    in_subagent: bool,
}

impl Converter {
    pub fn new(app: AppKind, first: Option<&Value>) -> Self {
        Self {
            app,
            paginated: first.is_some_and(|record| record["payload"]["history_mode"] == "paginated"),
            in_subagent: false,
        }
    }

    pub fn steps(&mut self, record: Option<&Value>) -> Vec<Step> {
        let Some(record) = record else {
            return vec![Step::Note(UNREADABLE.into())];
        };
        match self.app {
            AppKind::Claude => self.claude(record),
            AppKind::Codex => self.codex(record),
        }
    }

    fn claude(&mut self, record: &Value) -> Vec<Step> {
        let kind = record["type"].as_str().unwrap_or_default();
        if record["isSidechain"] == true {
            let first = !std::mem::replace(&mut self.in_subagent, true);
            return first
                .then(|| {
                    Step::Note(
                        "A subagent worked here. Its own steps are in the original App.".into(),
                    )
                })
                .into_iter()
                .collect();
        }
        if matches!(kind, "user" | "assistant") {
            self.in_subagent = false;
        }
        match kind {
            "user" => claude_user(record),
            "assistant" => claude_assistant(record),
            "attachment" => claude_queued(&record["attachment"]),
            "system" => match record["subtype"].as_str() {
                Some("compact_boundary") => vec![Step::Note(COMPACTED.into())],
                Some("informational" | "model_fallback") => note(record["content"].as_str()),
                Some("local_command") => note(
                    record["content"]
                        .as_str()
                        .and_then(command_output)
                        .as_deref(),
                ),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn codex(&mut self, record: &Value) -> Vec<Step> {
        let payload = &record["payload"];
        match (record["type"].as_str(), payload["type"].as_str()) {
            (Some("session_meta"), _) if payload["history_base"].is_object() => {
                vec![Step::Note(
                    "This chat was started from another one. Its earlier messages are in that chat."
                        .into(),
                )]
            }
            (Some("event_msg"), Some("task_complete" | "turn_complete")) => {
                vec![Step::Ended(TurnOutcome::Completed)]
            }
            (Some("event_msg"), Some("turn_aborted")) => {
                vec![Step::Ended(TurnOutcome::Interrupted)]
            }
            (Some("event_msg"), Some("item_completed")) if self.paginated => {
                codex_item(&payload["item"])
            }
            (Some("compacted"), _) if !self.paginated => vec![Step::Note(COMPACTED.into())],
            (Some("response_item"), Some(kind)) if !self.paginated => codex_response(kind, payload),
            _ => Vec::new(),
        }
    }
}

/// When a record was written, in milliseconds.
pub(super) fn written_at(record: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(record["timestamp"].as_str()?)
        .ok()
        .map(|at| at.timestamp_millis())
}

/// What a chat last ran with, in RMA's words, as far as its log says.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(super) struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
}

impl Settings {
    /// Reads the newest records first, until each setting is known.
    pub fn of<'a>(app: AppKind, newest_first: impl Iterator<Item = &'a Value>) -> Self {
        let mut found = Self::default();
        for record in newest_first {
            let (model, effort, permission) = match app {
                AppKind::Claude if record["isSidechain"] != true => (
                    record["message"]["model"]
                        .as_str()
                        .filter(|model| *model != "<synthetic>"),
                    record["effort"].as_str(),
                    record["permissionMode"].as_str().and_then(claude_mode),
                ),
                AppKind::Codex if record["type"] == "turn_context" => {
                    let turn = &record["payload"];
                    (
                        turn["model"].as_str(),
                        turn["effort"].as_str(),
                        codex_mode(turn),
                    )
                }
                _ => continue,
            };
            let keep = |slot: &mut Option<String>, value: Option<&str>| {
                if slot.is_none() {
                    *slot = value.map(str::to_owned);
                }
            };
            keep(&mut found.model, model);
            keep(&mut found.effort, effort);
            keep(&mut found.permission_mode, permission);
            if found.model.is_some() && found.effort.is_some() && found.permission_mode.is_some() {
                break;
            }
        }
        found
    }
}

fn claude_mode(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "default" => "manual",
        "acceptEdits" => "accept_edits",
        "plan" => "plan",
        "auto" => "auto",
        "bypassPermissions" => "bypass_permissions",
        _ => return None,
    })
}

/// The reverse of what the Codex driver sends. A pair RMA has no word for
/// stays unknown.
fn codex_mode(turn: &Value) -> Option<&'static str> {
    let sandbox = turn["sandbox_policy"]["type"].as_str()?;
    Some(match (turn["approval_policy"].as_str()?, sandbox) {
        ("never", "danger-full-access") => "bypass_permissions",
        ("on-request", "read-only") => "plan",
        ("on-request", "workspace-write") if turn["approvals_reviewer"] == "auto_review" => "auto",
        ("on-request", "workspace-write") => "accept_edits",
        ("untrusted", "workspace-write") => "manual",
        _ => return None,
    })
}

fn note(text: Option<&str>) -> Vec<Step> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| Step::Note(capped(text, MAX_OUTPUT)))
        .into_iter()
        .collect()
}

/// Text past `max` is cut, and says so.
fn capped(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n\n[{} more characters are in the original App]",
        &text[..end],
        text[end..].chars().count()
    )
}

fn capped_input(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(capped(text, MAX_WORDS)),
        Value::Array(items) => items.iter().map(capped_input).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), capped_input(value)))
            .collect::<Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

fn pictures(blocks: &[Value]) -> Vec<Picture> {
    content_images(blocks)
        .into_iter()
        .map(|image| Picture::Data(image.data))
        .collect()
}

fn between<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
}

fn command_output(text: &str) -> Option<String> {
    ["local-command-stdout", "local-command-stderr"]
        .iter()
        .find_map(|tag| between(text, tag))
        .filter(|said| !said.is_empty())
        .map(str::to_owned)
}

/// What the App wrote into a user's message for its model alone.
fn for_the_model(text: &str) -> bool {
    let text = text.trim_start();
    !display_text(text)
        || [
            "<task-notification>",
            "<ide_opened_file>",
            "<ide_selection>",
            "<cross-session-message",
            "<agent-message",
        ]
        .iter()
        .any(|tag| text.starts_with(tag))
}

fn person_said(text: &str) -> Option<String> {
    let words = crate::ledger::own_words(text);
    (!for_the_model(words)).then(|| capped(words, MAX_WORDS))
}

fn claude_user(record: &Value) -> Vec<Step> {
    if ["isMeta", "isCompactSummary", "isVisibleInTranscriptOnly"]
        .iter()
        .any(|key| record[*key] == true)
    {
        return Vec::new();
    }
    let content = &record["message"]["content"];
    let whole;
    let blocks = match content.as_str() {
        Some(text) => {
            whole = [json!({"type":"text","text":text})];
            &whole[..]
        }
        None => content.as_array().map(Vec::as_slice).unwrap_or_default(),
    };
    let mut steps = Vec::new();
    let mut said = Vec::new();
    let mut stopped = false;
    for block in blocks {
        match block["type"].as_str() {
            Some("text") => {
                let text = block["text"].as_str().unwrap_or_default();
                if text
                    .trim_start()
                    .starts_with("[Request interrupted by user")
                {
                    stopped = true;
                } else if let Some(name) = between(text, "command-name") {
                    let args = between(text, "command-args").unwrap_or_default();
                    said.push(format!("{name} {args}").trim().to_owned());
                } else if let Some(output) = command_output(text) {
                    steps.extend(note(Some(&output)));
                } else {
                    said.extend(person_said(text));
                }
            }
            Some("tool_result") => steps.push(claude_result(block)),
            Some("document") => {
                said.push("[A document is attached in the original App]".into());
            }
            _ => {}
        }
    }
    let images = pictures(blocks);
    if !said.is_empty() || !images.is_empty() {
        steps.push(Step::User {
            text: said.join("\n\n"),
            images,
        });
    }
    if stopped {
        steps.push(Step::Ended(TurnOutcome::Interrupted));
    }
    steps
}

fn claude_result(block: &Value) -> Step {
    let content = &block["content"];
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let output = content
        .as_str()
        .map_or_else(|| content_text(blocks), str::to_owned);
    Step::Finished {
        call: block["tool_use_id"].as_str().unwrap_or_default().into(),
        name: None,
        output: capped(&output, MAX_OUTPUT),
        is_error: block["is_error"] == true,
        images: pictures(blocks),
    }
}

fn claude_assistant(record: &Value) -> Vec<Step> {
    let blocks = record["message"]["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if record["isApiErrorMessage"] == true {
        return note(Some(&content_text(blocks)));
    }
    let mut steps = blocks
        .iter()
        .filter_map(|block| match block["type"].as_str()? {
            "text" => assistant(block["text"].as_str()?),
            "tool_use" | "server_tool_use" => Some(Step::Started {
                call: block["id"].as_str().unwrap_or_default().into(),
                name: block["name"].as_str().unwrap_or("Tool").into(),
                input: capped_input(&block["input"]),
            }),
            "thinking" | "redacted_thinking" => None,
            kind if kind.ends_with("_tool_result") => Some(Step::Finished {
                call: block["tool_use_id"].as_str().unwrap_or_default().into(),
                name: None,
                output: capped(
                    &content_text(
                        block["content"]
                            .as_array()
                            .map(Vec::as_slice)
                            .unwrap_or_default(),
                    ),
                    MAX_OUTPUT,
                ),
                is_error: false,
                images: Vec::new(),
            }),
            kind => Some(unknown(kind)),
        })
        .collect::<Vec<_>>();
    if turn_open(AppKind::Claude, std::iter::once(record)) == Some(false) {
        steps.push(Step::Ended(TurnOutcome::Completed));
    }
    steps
}

fn assistant(text: &str) -> Option<Step> {
    (!text.trim().is_empty()).then(|| Step::Assistant {
        text: capped(text, MAX_WORDS),
    })
}

fn unknown(kind: &str) -> Step {
    let kind: String = kind.chars().take(60).collect();
    Step::Note(format!(
        "The original App recorded a step RMA can't show yet ({kind})."
    ))
}

/// A message the person sent while the App was still working.
fn claude_queued(attachment: &Value) -> Vec<Step> {
    let by_person = attachment["type"] == "queued_command"
        && attachment["commandMode"] == "prompt"
        && (attachment["origin"].is_null() || attachment["origin"]["kind"] == "human");
    if !by_person {
        return Vec::new();
    }
    let prompt = &attachment["prompt"];
    let blocks = prompt.as_array().map(Vec::as_slice).unwrap_or_default();
    let text = prompt
        .as_str()
        .into_iter()
        .chain(blocks.iter().filter_map(|block| block["text"].as_str()))
        .filter_map(person_said)
        .collect::<Vec<_>>()
        .join("\n\n");
    let images = pictures(blocks);
    if text.is_empty() && images.is_empty() {
        return Vec::new();
    }
    vec![Step::User { text, images }]
}

fn pair(
    call: String,
    name: String,
    input: Value,
    output: &str,
    is_error: bool,
    images: Vec<Picture>,
) -> Vec<Step> {
    vec![
        Step::Started {
            call: call.clone(),
            name: name.clone(),
            input: capped_input(&input),
        },
        Step::Finished {
            call,
            name: Some(name),
            output: capped(output, MAX_OUTPUT),
            is_error,
            images,
        },
    ]
}

/// `[shell, "-Command", script]` is the script; anything else is its words.
fn command_line(command: &Value) -> String {
    let words = command
        .as_array()
        .map(|words| words.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    match words[..] {
        [_, "-Command" | "-c" | "-lc" | "/c", script] => script.to_owned(),
        [] => command.as_str().unwrap_or_default().to_owned(),
        _ => words.join(" "),
    }
}

fn codex_item(item: &Value) -> Vec<Step> {
    let field = |key: &str| item[key].as_str().unwrap_or_default();
    let call = field("id").to_owned();
    let failed = item["status"] == "failed" || item["status"] == "declined";
    let content = item["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    match field("type") {
        "UserMessage" => codex_user(content),
        "AgentMessage" => assistant(&content_text(content)).into_iter().collect(),
        "Reasoning" => Vec::new(),
        "ContextCompaction" => vec![Step::Note(COMPACTED.into())],
        "CommandExecution" => pair(
            call,
            "commandExecution".into(),
            json!({"command": command_line(&item["command"]), "cwd": item["cwd"]}),
            field("aggregated_output"),
            failed || item["exit_code"].as_i64().is_some_and(|code| code != 0),
            Vec::new(),
        ),
        "FileChange" => {
            let changes = item["changes"]
                .as_object()
                .map(|changes| changes.iter().map(|(p, c)| file_change(p, c)).collect())
                .unwrap_or_default();
            file_changes(call, changes, failed)
        }
        "McpToolCall" => {
            let result = item["result"]["content"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let error = item["error"]["message"].as_str();
            let words = content_text(result);
            pair(
                call,
                format!("mcp__{}__{}", field("server"), field("tool")),
                item["arguments"].clone(),
                error.unwrap_or(&words),
                failed || error.is_some() || item["result"]["isError"] == true,
                pictures(result),
            )
        }
        "ImageView" => {
            let path = field("path");
            pair(
                call,
                "view_image".into(),
                json!({"path": path}),
                "",
                false,
                vec![Picture::File(path.into())],
            )
        }
        "CollabAgentToolCall" => {
            let reports = item["agents_states"]
                .as_object()
                .map(|agents| {
                    agents
                        .values()
                        .filter_map(|agent| agent["message"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n\n")
                })
                .unwrap_or_default();
            pair(
                call,
                field("tool").into(),
                json!({"prompt": item["prompt"]}),
                &reports,
                failed,
                Vec::new(),
            )
        }
        // Each message to a subagent and its end are the same kind of item.
        "SubAgentActivity" if item["kind"] == "started" => pair(
            call,
            "spawn_agent".into(),
            json!({"agentPath": item["agent_path"], "model": item["model"]}),
            "",
            false,
            Vec::new(),
        ),
        "SubAgentActivity" => Vec::new(),
        "FunctionCallOutput" => pair(
            call,
            field("name").into(),
            Value::Null,
            field("output"),
            failed,
            Vec::new(),
        ),
        "Extension" if item["kind"] == "web.search" => pair(
            call,
            "web_search".into(),
            json!({"query": item["query"]}),
            "",
            failed,
            Vec::new(),
        ),
        "Extension" if item["kind"] == "clock.sleep" => pair(
            call,
            "sleep".into(),
            json!({"durationMs": item["durationMs"]}),
            "",
            failed,
            Vec::new(),
        ),
        "Extension" => vec![unknown(item["kind"].as_str().unwrap_or("Extension"))],
        kind => vec![unknown(kind)],
    }
}

fn codex_user(content: &[Value]) -> Vec<Step> {
    let text = content
        .iter()
        .filter_map(|block| block["text"].as_str())
        .filter_map(person_said)
        .collect::<Vec<_>>()
        .join("\n\n");
    let images = content
        .iter()
        .filter_map(|block| match block["type"].as_str()? {
            "local_image" => Some(Picture::File(block["path"].as_str()?.into())),
            "image" | "input_image" => block["image_url"]
                .as_str()?
                .split_once(";base64,")
                .map(|(_, data)| Picture::Data(data.to_owned())),
            _ => None,
        })
        .collect::<Vec<_>>();
    if text.is_empty() && images.is_empty() {
        return Vec::new();
    }
    vec![Step::User { text, images }]
}

fn prefixed(text: &str, sign: char) -> String {
    text.lines().map(|line| format!("{sign}{line}\n")).collect()
}

fn file_change(path: &str, change: &Value) -> Value {
    let kind = change["type"].as_str().unwrap_or("update");
    let content = change["content"].as_str().unwrap_or_default();
    let diff = match kind {
        "add" => prefixed(content, '+'),
        "delete" => prefixed(content, '-'),
        _ => change["unified_diff"].as_str().unwrap_or_default().into(),
    };
    json!({
        "path": path,
        "kind": {"type": kind, "move_path": change["move_path"]},
        "diff": capped(&diff, MAX_WORDS),
    })
}

fn file_changes(call: String, changes: Vec<Value>, failed: bool) -> Vec<Step> {
    let input = json!({"changes": changes});
    vec![
        Step::Started {
            call: call.clone(),
            name: "fileChange".into(),
            input: input.clone(),
        },
        // The card reads this as JSON, so it is never cut.
        Step::Finished {
            call,
            name: Some("fileChange".into()),
            output: input.to_string(),
            is_error: failed,
            images: Vec::new(),
        },
    ]
}

/// The files in an `apply_patch` call.
fn patch_changes(patch: &str) -> Vec<Value> {
    let mut changes: Vec<(String, &str, String)> = Vec::new();
    for line in patch.lines() {
        let start = [
            ("*** Add File: ", "add"),
            ("*** Update File: ", "update"),
            ("*** Delete File: ", "delete"),
        ]
        .iter()
        .find_map(|(mark, kind)| Some((line.strip_prefix(mark)?, *kind)));
        if let Some((path, kind)) = start {
            changes.push((path.trim().into(), kind, String::new()));
        } else if let Some((_, _, diff)) = changes.last_mut() {
            if !line.starts_with("*** ") {
                diff.push_str(line);
                diff.push('\n');
            }
        }
    }
    changes
        .into_iter()
        .map(|(path, kind, diff)| json!({"path": path, "kind": {"type": kind}, "diff": diff}))
        .collect()
}

/// Logs from before Codex wrote whole items: what the model was sent and said.
fn codex_response(kind: &str, payload: &Value) -> Vec<Step> {
    let field = |key: &str| payload[key].as_str().unwrap_or_default();
    let content = payload["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    match kind {
        "message" => match payload["role"].as_str() {
            Some("user") => codex_user(content),
            Some("assistant") => assistant(&content_text(content)).into_iter().collect(),
            // Developer and system messages are instructions.
            _ => Vec::new(),
        },
        "function_call" | "custom_tool_call" => {
            let raw = if kind == "function_call" {
                field("arguments")
            } else {
                field("input")
            };
            let args = serde_json::from_str::<Value>(raw)
                .ok()
                .filter(Value::is_object);
            let call = field("call_id").to_owned();
            if field("name") == "apply_patch" {
                let patch = args.as_ref().and_then(|a| a["input"].as_str());
                let changes = patch_changes(patch.unwrap_or(raw));
                if !changes.is_empty() {
                    return vec![Step::Started {
                        call,
                        name: "fileChange".into(),
                        input: json!({"changes": changes}),
                    }];
                }
            }
            let command = args.as_ref().and_then(|args| {
                [&args["command"], &args["cmd"]]
                    .into_iter()
                    .map(command_line)
                    .find(|line| !line.is_empty())
            });
            let (name, input) = match command {
                Some(command) => ("commandExecution", json!({"command": command})),
                None => (field("name"), args.unwrap_or_else(|| json!({"input": raw}))),
            };
            vec![Step::Started {
                call,
                name: name.into(),
                input: capped_input(&input),
            }]
        }
        "function_call_output" | "custom_tool_call_output" => {
            let output = &payload["output"];
            let nested = output
                .as_str()
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .filter(|value| value["output"].is_string());
            let blocks = output.as_array().map(Vec::as_slice).unwrap_or_default();
            let text = match &nested {
                Some(value) => value["output"].as_str().unwrap_or_default().to_owned(),
                None => output
                    .as_str()
                    .map_or_else(|| content_text(blocks), str::to_owned),
            };
            vec![Step::Finished {
                call: field("call_id").into(),
                name: None,
                output: capped(&text, MAX_OUTPUT),
                is_error: nested.is_some_and(|value| {
                    value["metadata"]["exit_code"]
                        .as_i64()
                        .is_some_and(|code| code != 0)
                }),
                images: Vec::new(),
            }]
        }
        "local_shell_call" => vec![Step::Started {
            call: field("call_id").into(),
            name: "commandExecution".into(),
            input: json!({"command": command_line(&payload["action"]["command"])}),
        }],
        "web_search_call" => pair(
            field("id").into(),
            "web_search".into(),
            json!({"query": payload["action"]["query"]}),
            "",
            false,
            Vec::new(),
        ),
        "reasoning" | "additional_tools" | "configuration_update" | "agent_message" => Vec::new(),
        kind => vec![unknown(kind)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(records: &[Value]) -> Vec<Step> {
        let mut converter = Converter::new(AppKind::Claude, records.first());
        records
            .iter()
            .flat_map(|record| converter.steps(Some(record)))
            .collect()
    }

    fn codex(mode: &str, records: &[Value]) -> Vec<Step> {
        let first = json!({"type":"session_meta","payload":{"history_mode":mode}});
        let mut converter = Converter::new(AppKind::Codex, Some(&first));
        records
            .iter()
            .flat_map(|record| converter.steps(Some(record)))
            .collect()
    }

    fn user(content: Value) -> Value {
        json!({"type":"user","message":{"role":"user","content":content}})
    }

    #[test]
    fn a_claude_step_keeps_its_command_result_and_picture() {
        let steps = claude(&[
            user(json!("Take a look")),
            json!({"type":"assistant","message":{"content":[
                {"type":"thinking","thinking":"private"},
                {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}
            ]}}),
            user(
                json!([{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":[
                    {"type":"text","text":"no such folder"},
                    {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}
                ]}]),
            ),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Done"}]}}),
        ]);
        assert_eq!(
            steps,
            [
                Step::User {
                    text: "Take a look".into(),
                    images: vec![]
                },
                Step::Started {
                    call: "t1".into(),
                    name: "Bash".into(),
                    input: json!({"command":"ls"})
                },
                Step::Finished {
                    call: "t1".into(),
                    name: None,
                    output: "no such folder".into(),
                    is_error: true,
                    images: vec![Picture::Data("AAAA".into())]
                },
                Step::Assistant {
                    text: "Done".into()
                },
            ]
        );
    }

    #[test]
    fn hidden_claude_text_never_shows() {
        let mut meta = user(json!("secret instructions"));
        meta["isMeta"] = json!(true);
        let mut summary = user(json!("a summary for the model"));
        summary["isCompactSummary"] = json!(true);
        let steps = claude(&[
            meta,
            summary,
            user(json!("<system-reminder>hidden</system-reminder>")),
            user(json!("<task-notification>hidden</task-notification>")),
            user(json!([
                {"type":"text","text":"<ide_opened_file>hidden</ide_opened_file>"},
                {"type":"text","text":"Shown"}
            ])),
            json!({"type":"attachment","attachment":{"type":"environment","text":"hidden"}}),
        ]);
        assert_eq!(
            steps,
            [Step::User {
                text: "Shown".into(),
                images: vec![]
            }]
        );
    }

    #[test]
    fn claude_commands_stops_queued_words_and_compactions_show() {
        let steps = claude(&[
            user(json!(
                "<command-name>/model</command-name><command-args>opus</command-args>"
            )),
            user(json!(
                "<local-command-stdout>Set model</local-command-stdout>"
            )),
            json!({"type":"attachment","attachment":{
                "type":"queued_command","commandMode":"prompt","origin":{"kind":"human"},
                "prompt":"And this too"
            }}),
            json!({"type":"attachment","attachment":{
                "type":"queued_command","commandMode":"prompt","origin":{"kind":"peer"},
                "prompt":"not the person"
            }}),
            json!({"type":"system","subtype":"compact_boundary","content":"Conversation compacted"}),
            user(json!([{"type":"text","text":"[Request interrupted by user]"}])),
        ]);
        let said = |text: &str| Step::User {
            text: text.into(),
            images: vec![],
        };
        assert_eq!(
            steps,
            [
                said("/model opus"),
                Step::Note("Set model".into()),
                said("And this too"),
                Step::Note(COMPACTED.into()),
                Step::Ended(TurnOutcome::Interrupted),
            ]
        );
    }

    #[test]
    fn whole_codex_items_are_read_once() {
        let done = |item: Value| json!({"type":"event_msg","payload":{"type":"item_completed","item":item}});
        let steps = codex(
            "paginated",
            &[
                // The same command as the model asked for it: not shown twice.
                json!({"type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{}"}}),
                done(json!({"type":"Reasoning","id":"r"})),
                done(
                    json!({"type":"CommandExecution","id":"c1","command":["pwsh","-Command","dir"],
                    "cwd":"C:/x","aggregated_output":"files","exit_code":1,"status":"failed"}),
                ),
                done(
                    json!({"type":"FileChange","id":"f1","status":"completed","changes":{
                    "a.txt":{"type":"add","content":"one\ntwo\n"}}}),
                ),
                done(json!({"type":"NewKind","id":"n"})),
                json!({"type":"event_msg","payload":{"type":"task_complete"}}),
            ],
        );
        assert_eq!(steps.len(), 6, "{steps:?}");
        assert!(matches!(&steps[0], Step::Started { input, .. } if input["command"] == "dir"));
        assert!(
            matches!(&steps[1], Step::Finished { output, is_error: true, .. } if output == "files")
        );
        let Step::Finished { output, .. } = &steps[3] else {
            panic!("{:?}", steps[3]);
        };
        let card: Value = serde_json::from_str(output).unwrap();
        assert_eq!(card["changes"][0]["diff"], "+one\n+two\n");
        assert!(matches!(&steps[4], Step::Note(text) if text.contains("NewKind")));
        assert_eq!(steps[5], Step::Ended(TurnOutcome::Completed));
    }

    #[test]
    fn older_codex_logs_show_their_calls() {
        let item = |payload: Value| json!({"type":"response_item","payload":payload});
        let steps = codex(
            "",
            &[
                item(
                    json!({"type":"message","role":"developer","content":[{"type":"input_text","text":"rules"}]}),
                ),
                item(json!({"type":"function_call","name":"shell","call_id":"1",
                    "arguments":"{\"command\":[\"bash\",\"-lc\",\"ls\"]}"})),
                item(json!({"type":"function_call_output","call_id":"1",
                    "output":"{\"output\":\"a.txt\",\"metadata\":{\"exit_code\":0}}"})),
                item(
                    json!({"type":"custom_tool_call","name":"apply_patch","call_id":"2",
                    "input":"*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch"}),
                ),
            ],
        );
        assert_eq!(steps.len(), 3, "{steps:?}");
        assert!(matches!(&steps[0], Step::Started { input, .. } if input["command"] == "ls"));
        assert!(
            matches!(&steps[1], Step::Finished { output, is_error: false, .. } if output == "a.txt")
        );
        assert!(matches!(&steps[2], Step::Started { input, .. }
            if input["changes"][0]["path"] == "a.txt" && input["changes"][0]["diff"] == "@@\n-old\n+new\n"));
    }

    #[test]
    fn settings_come_from_the_newest_record_that_says() {
        let newest_first = [
            json!({"type":"assistant","message":{"model":"<synthetic>"}}),
            json!({"type":"assistant","effort":"high","message":{"model":"opus"}}),
            json!({"type":"user","permissionMode":"acceptEdits"}),
            json!({"type":"user","permissionMode":"plan"}),
        ];
        let found = Settings::of(AppKind::Claude, newest_first.iter());
        assert_eq!(found.model.as_deref(), Some("opus"));
        assert_eq!(found.effort.as_deref(), Some("high"));
        assert_eq!(found.permission_mode.as_deref(), Some("accept_edits"));
        let turn = json!({"type":"turn_context","payload":{"model":"gpt","approval_policy":"never",
            "sandbox_policy":{"type":"workspace-write"}}});
        let found = Settings::of(AppKind::Codex, std::iter::once(&turn));
        assert_eq!(found.model.as_deref(), Some("gpt"));
        assert_eq!(found.permission_mode, None, "never widened to full access");
    }

    #[test]
    fn what_is_cut_or_unreadable_says_so() {
        let long = "x".repeat(MAX_OUTPUT + 7);
        assert!(capped(&long, MAX_OUTPUT).ends_with("[7 more characters are in the original App]"));
        let mut converter = Converter::new(AppKind::Claude, None);
        assert_eq!(converter.steps(None), [Step::Note(UNREADABLE.into())]);
    }
}
