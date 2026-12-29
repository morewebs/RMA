//! The team tools agents get through OpenRemote's MCP server (`agents_*`):
//! what each is called and takes, which only read (those never ask the
//! user), and the routes the chat's MCP server and console use. Team MCP tool
//! execution routes stay local-only; settings and stop routes exposed to
//! peers are governed by `PEER_ROUTES` (`docs/cloud-trust-model.md`).

use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::SessionId;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::App;
use crate::supervisor::{DiffAsk, Offer, ReadPage, SpawnRequest, Supervisor};

/// Which chats a tool is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    /// A chat that may start workers.
    Spawn,
    /// A chat that has workers, or may have.
    Manage,
    /// A chat that has a lead.
    Report,
    /// Consolidated lead/sibling tool (offered when spawn, manage, or sideways).
    CompactTeam,
}

/// One tool as MCP lists it.
pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    /// Reading never asks; starting, messaging and stopping do, unless the
    /// chat allows them.
    pub reads: bool,
    group: Group,
    schema: fn() -> Value,
}

impl Tool {
    fn listing(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": (self.schema)(),
            "annotations": {"readOnlyHint": self.reads},
        })
    }

    fn offered(&self, offer: Offer) -> bool {
        // A read-only chat sets no one to work.
        if offer.read_only && !self.reads {
            return false;
        }
        match self.group {
            Group::Spawn => offer.spawn,
            Group::Manage => offer.manage || (offer.sideways && works_with_siblings(self.name)),
            Group::Report => offer.report,
            Group::CompactTeam => offer.spawn || offer.manage || offer.sideways,
        }
    }
}

fn object(props: Value, required: &[&str]) -> Value {
    let mut schema = json!({"type": "object", "properties": props});
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn agent_prop() -> Value {
    json!({"type": "string", "description": "Agent id (from agents_list or agents_spawn), or its first 6+ characters."})
}

pub const TOOLS: &[Tool] = &[
    Tool {
        name: "agents_harnesses",
        description: "List Apps and permissions available to workers. Pass a harness id for its model and effort catalog.",
        reads: true,
        group: Group::Spawn,
        schema: || object(json!({"harness": {"type": "string"}}), &[]),
    },
    Tool {
        name: "agents_spawn",
        description: "Start a worker for an independent task, in your folder or its own git worktree. Give a self-contained brief (goal, files, limits, deliverable); it has no conversation history. Returns its id. Its final reply comes back as a report.",
        reads: false,
        group: Group::Spawn,
        schema: || {
            object(
                json!({
                    "harness": {"type": "string", "description": "Id from agents_harnesses, like claude or codex."},
                    "brief": {"type": "string", "description": "The task, and what to put in the final message."},
                    "title": {"type": "string", "description": "Short chat name (60 chars). Default: from the brief."},
                    "model": {"type": "string", "description": "Default: the harness's own."},
                    "effort": {"type": "string", "description": "Default: the model's own."},
                    "permission": {"type": "string", "description": "Leave out: workers run with the permission the user set for them, or gave this chat."},
                    "workspace": {"type": "string", "enum": ["inherit", "worktree"], "description": "worktree: a new branch from your last commit."},
                    "branch": {"type": "string"},
                    "base_branch": {"type": "string"},
                    "start_id": {"type": "string", "description": "Retry key: the same key returns the same worker."},
                    "machine": {"type": "string", "description": MACHINE},
                }),
                &["harness", "brief"],
            )
        },
    },
    Tool {
        name: "agents_list",
        description: "List team members you can work with: ids, Apps and status. Includes siblings when allowed.",
        reads: true,
        group: Group::Manage,
        schema: || object(json!({}), &[]),
    },
    Tool {
        name: "agents_read",
        description: "What one of your workers did: its newest message, and the number to pass as before for earlier ones. Each tool call is one line.",
        reads: true,
        group: Group::Manage,
        schema: || {
            object(
                json!({
                    "agent": agent_prop(),
                    "tail": {"type": "integer", "description": "This many messages, whole; 0 for all that fit."},
                    "before": {"type": "integer", "description": "The messages before this number."},
                }),
                &["agent"],
            )
        },
    },
    Tool {
        name: "agents_wait",
        description: "Wait for a worker to finish or send a note (answers with its report), or for timeout_s seconds, then says what changed. A message for you ends it too. Reports also reach you by themselves, so ending your turn is as good.",
        reads: true,
        group: Group::Manage,
        schema: || {
            object(
                json!({
                    "timeout_s": {"type": "integer", "description": "Default and most: 240 on Codex, 110 on Claude Code, 40 on other Apps."},
                    "agent": {"type": "string", "description": "Only this worker's id."},
                    "wait_mode": {"type": "string", "enum": ["any", "all"]},
                }),
                &[],
            )
        },
    },
    Tool {
        name: "agents_report",
        description: "Send your lead a note without ending your turn: progress, a question you cannot settle, or that you are blocked. Your final message is already your report; do not repeat it here. Notes under 15 seconds apart are refused.",
        reads: true,
        group: Group::Report,
        schema: || {
            object(
                json!({
                    "text": {"type": "string"},
                    "status": {"type": "string", "description": "A few words on where you stand, like \"blocked\" or \"half done\"."},
                }),
                &["text"],
            )
        },
    },
    Tool {
        name: "agents_message",
        description: "Message a worker or permitted sibling. Queues by default; steer delivers during its current turn; release also sends what an interrupt, stop or failed turn held.",
        reads: false,
        group: Group::Manage,
        schema: || {
            object(
                json!({
                    "agent": agent_prop(),
                    "text": {"type": "string", "description": "The message."},
                    "mode": {"type": "string", "enum": MESSAGE_MODES},
                }),
                &["agent", "text"],
            )
        },
    },
    Tool {
        name: "agents_stop",
        description: "Stop one of your workers, and any workers it started. Use it when a worker is no longer needed or is going the wrong way.",
        reads: false,
        group: Group::Manage,
        schema: || object(json!({"agent": agent_prop()}), &["agent"]),
    },
];

/// Where a worker starts.
const MACHINE: &str = "Default \"local\". Another machine's name or id (see machines): the worker gets your committed files in a worktree there, and its work comes back to your repository as a branch.";

/// How a message reaches a worker: behind its turn, into its turn, or
/// behind its turn with what its held queue keeps sent on too.
const MESSAGE_MODES: &[&str] = &["queue", "steer", "release"];

/// What `agents_query` does, by its `action`: each only reads.
const QUERY_ACTIONS: &[&str] = &["harnesses", "list", "read", "wait", "diff", "machines"];

/// What `agents_act` does, by its `action`.
const ACT_ACTIONS: &[&str] = &[
    "spawn",
    "message",
    "interrupt",
    "resume",
    "stop",
    "stop_all",
    "clean",
];

/// What each action of the compact pair does, for the schema lookup: the
/// classic tool that does the same where there is one (its schema has
/// every argument), else a line of its own.
const ACTIONS: &[(&str, &str, &str)] = &[
    ("agents_query", "harnesses", "agents_harnesses"),
    ("agents_query", "list", "agents_list"),
    ("agents_query", "read", "agents_read"),
    ("agents_query", "wait", "agents_wait"),
    (
        "agents_query",
        "diff",
        "A worker's changes against its worktree's base, or everything uncommitted in a folder it shares. A long diff starts with the list of files; page gives the next part, path one file or folder, stat the list only.",
    ),
    (
        "agents_query",
        "machines",
        "The user's machines a worker can start on, and the Apps each has for it.",
    ),
    ("agents_act", "spawn", "agents_spawn"),
    ("agents_act", "message", "agents_message"),
    (
        "agents_act",
        "interrupt",
        "Interrupt a worker's running turn. It stays up, and what is queued for it is held until a message with mode release.",
    ),
    (
        "agents_act",
        "resume",
        "Start a stopped or failed worker again on its conversation, within the user's limits.",
    ),
    ("agents_act", "stop", "agents_stop"),
    (
        "agents_act",
        "stop_all",
        "Stop every worker under you; you keep running.",
    ),
    (
        "agents_act",
        "clean",
        "Remove a stopped or idle worker's git worktree and keep its branch. force also discards work no branch holds.",
    ),
];

/// How an agent calls one team action with the tools its chat is listed:
/// an action of the compact pair, or a classic tool of its own. `None`
/// where the classic tools have no way to do it. A chat with a lead is
/// listed `agents_report` in both, so a note is always that tool.
pub(crate) fn how_to(compact: bool, action: &str) -> Option<String> {
    if action == "report" {
        return Some("agents_report".into());
    }
    if compact {
        let tool = if QUERY_ACTIONS.contains(&action) {
            "agents_query"
        } else {
            "agents_act"
        };
        return Some(format!("{tool}(action:\"{action}\")"));
    }
    let classic = match action {
        "harnesses" => "agents_harnesses",
        "spawn" => "agents_spawn",
        "list" => "agents_list",
        "read" => "agents_read",
        "wait" => "agents_wait",
        "message" => "agents_message",
        "stop" => "agents_stop",
        _ => return None,
    };
    Some(classic.into())
}

/// The same call with more arguments, in the words of the pair.
pub(crate) fn how_to_with(compact: bool, action: &str, arguments: &str) -> Option<String> {
    let call = how_to(compact, action)?;
    Some(match call.strip_suffix(')') {
        Some(open) => format!("{open}, {arguments})"),
        None => format!("{call}({arguments})"),
    })
}

pub const COMPACT_TOOLS: &[Tool] = &[
    Tool {
        name: "agents_query",
        description: "Check on worker agents, or wait for a report. harnesses: the Apps for them.",
        reads: true,
        group: Group::CompactTeam,
        schema: || {
            object(
                json!({
                    "action": {"type": "string", "enum": QUERY_ACTIONS},
                    "harness": {"type": "string"},
                    "agent": {"type": "string"},
                    "tail": {"type": "integer"},
                    "before": {"type": "integer"},
                    "timeout_s": {"type": "integer"},
                    "wait_mode": {"type": "string", "enum": ["any", "all"]},
                    "stat": {"type": "boolean"},
                    "path": {"type": "string"},
                    "page": {"type": "integer"},
                }),
                &["action"],
            )
        },
    },
    Tool {
        name: "agents_act",
        description: "Start (spawn) or manage worker agents. A worker knows only its brief.",
        reads: false,
        group: Group::CompactTeam,
        schema: || {
            object(
                json!({
                    "action": {"type": "string", "enum": ACT_ACTIONS},
                    "harness": {"type": "string"},
                    "brief": {"type": "string"},
                    "title": {"type": "string"},
                    "model": {"type": "string"},
                    "effort": {"type": "string"},
                    "workspace": {"type": "string", "enum": ["inherit", "worktree"]},
                    "branch": {"type": "string"},
                    "base_branch": {"type": "string"},
                    "machine": {"type": "string"},
                    "start_id": {"type": "string"},
                    "agent": {"type": "string"},
                    "text": {"type": "string"},
                    "mode": {"type": "string", "enum": MESSAGE_MODES},
                    "force": {"type": "boolean"},
                }),
                &["action"],
            )
        },
    },
    Tool {
        name: "agents_report",
        description: "Send your lead a note without ending your turn, at most every 15 s.",
        reads: true,
        group: Group::Report,
        schema: || {
            object(
                json!({
                    "text": {"type": "string"},
                    "status": {"type": "string"},
                }),
                &["text"],
            )
        },
    },
];

/// The tools that never ask, in Claude Code's own names for an MCP tool
/// (`mcp__<server>__<tool>`), for its allowed-tools list.
pub fn reading_tool_names(server: &str) -> Vec<String> {
    let mut names: Vec<String> = TOOLS
        .iter()
        .filter(|t| t.reads)
        .map(|t| format!("mcp__{server}__{}", t.name))
        .collect();
    for tool in COMPACT_TOOLS.iter().filter(|t| t.reads) {
        let full = format!("mcp__{server}__{}", tool.name);
        if !names.contains(&full) {
            names.push(full);
        }
    }
    names
}

/// Whether a tool manages workers (list, read, wait, message, stop): a chat's
/// MCP server can hold these back until the chat has workers.
pub fn manages(name: &str) -> bool {
    TOOLS
        .iter()
        .any(|t| t.name == name && t.group == Group::Manage)
}

/// Sibling messaging does not grant control of or read access to siblings.
pub fn works_with_siblings(name: &str) -> bool {
    matches!(name, "agents_list" | "agents_message")
}

/// The tools a chat is offered, as MCP lists them.
pub fn listing(offer: Offer) -> Vec<Value> {
    listing_for(offer, true)
}

/// The tools a chat is offered, choosing between the consolidated compact
/// pair (`agents_query` + `agents_act`) and the classic 8-tool surface.
/// Leaf workers that cannot spawn receive only `agents_report` in both modes.
/// A worker that can also lead gets `agents_report` beside the pair: it
/// only reads, so its notes run without asking, as a leaf's do.
pub fn listing_for(offer: Offer, compact: bool) -> Vec<Value> {
    let tools = if compact { COMPACT_TOOLS } else { TOOLS };
    tools
        .iter()
        .filter(|t| t.offered(offer))
        .map(Tool::listing)
        .collect()
}

/// The tools a chat is offered with all the listing leaves out, for the
/// schema lookup (`rma_tool_schema`) only: it costs a request nothing. In
/// compact mode each argument of the pair gets the words its classic tool
/// gives it, each action says what it does, and the classic tools the pair
/// stands for come after, each saying how to call it here.
pub fn detailed_listing(offer: Offer, compact: bool) -> Vec<Value> {
    if !compact {
        return listing_for(offer, compact);
    }
    let mut tools = listing_with_words(offer);
    for listed in &mut tools {
        let actions = actions_of(listed["name"].as_str().unwrap_or_default());
        if !actions.is_empty() {
            listed["actions"] = Value::Object(actions);
        }
    }
    for mut tool in listing_for(offer, false) {
        let name = tool["name"].as_str().unwrap_or_default().to_string();
        if tools.iter().any(|t| t["name"] == name.as_str()) {
            continue;
        }
        if let Some((_, action, _)) = ACTIONS.iter().find(|(_, _, what)| *what == name) {
            tool["call_as"] = json!(how_to(true, action));
        }
        tools.push(tool);
    }
    tools
}

/// The tools a chat is offered, each said in full in its own schema, for a
/// list that has no schema lookup beside it. What an action does goes with
/// the `action` argument: a client keeps only the fields MCP knows.
pub fn full_listing(offer: Offer, compact: bool) -> Vec<Value> {
    if !compact {
        return listing_for(offer, compact);
    }
    let mut tools = listing_with_words(offer);
    for listed in &mut tools {
        let actions = actions_of(listed["name"].as_str().unwrap_or_default());
        if !actions.is_empty() {
            let said: Vec<String> = actions
                .iter()
                .map(|(action, what)| format!("{action}: {}", what.as_str().unwrap_or_default()))
                .collect();
            listed["inputSchema"]["properties"]["action"]["description"] = json!(said.join("\n"));
        }
    }
    // The words name the classic tools, which this list does not have.
    let mut words = Value::Array(tools).to_string();
    for (tool, action, classic) in ACTIONS {
        if classic.starts_with("agents_") {
            words = words.replace(classic, &format!("{tool} {action}"));
        }
    }
    serde_json::from_str(&words).unwrap_or_default()
}

/// What each action of a tool of the compact pair does, in the pair's order.
fn actions_of(name: &str) -> serde_json::Map<String, Value> {
    ACTIONS
        .iter()
        .filter(|(tool, _, _)| *tool == name)
        .map(|(_, action, what)| {
            let what = TOOLS
                .iter()
                .find(|t| t.name == *what)
                .map_or(*what, |t| t.description);
            (action.to_string(), json!(what))
        })
        .collect()
}

/// The compact pair, each argument in the words its classic tool gives it.
fn listing_with_words(offer: Offer) -> Vec<Value> {
    let mut tools = listing_for(offer, true);
    let mut words: serde_json::Map<String, Value> = serde_json::Map::new();
    for tool in TOOLS {
        let schema = (tool.schema)();
        for (key, prop) in schema["properties"].as_object().into_iter().flatten() {
            if let Some(said) = prop.get("description") {
                words.entry(key.clone()).or_insert_with(|| said.clone());
            }
        }
    }
    for listed in &mut tools {
        if let Some(props) = listed["inputSchema"]["properties"].as_object_mut() {
            for (key, prop) in props.iter_mut() {
                if prop.get("description").is_none() {
                    if let Some(said) = words.get(key) {
                        prop["description"] = said.clone();
                    }
                }
            }
        }
    }
    tools
}

fn text_result(text: String) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

fn error_result(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": true})
}

/// A whole number, also one an App sent as text or as `10.0`.
pub(crate) fn number_arg(args: &Value, key: &str) -> Option<usize> {
    let value = args.get(key)?;
    if let Some(number) = value.as_u64() {
        return Some(number as usize);
    }
    let number = match value.as_str() {
        Some(text) => text.trim().parse().ok()?,
        None => value.as_f64()?,
    };
    (number >= 0.0 && number.fract() == 0.0).then_some(number as usize)
}

fn page_arg(args: &Value) -> ReadPage {
    ReadPage {
        tail: number_arg(args, "tail"),
        before: number_arg(args, "before"),
    }
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(Value::as_str).map(str::to_string)
}

/// One tool call from a chat's agent, answered as an MCP tool result: a
/// refusal is an error result the agent reads, never a failed request.
///
/// `outside_turn` is for a call that is not the agent's own: one a script
/// or a person at a terminal makes for the chat (`rma-cli team`). `holds_s` is
/// how long the one asking keeps its request open, when it says.
pub async fn call(
    supervisor: &Arc<Supervisor>,
    caller: &SessionId,
    name: &str,
    args: &Value,
    outside_turn: bool,
    holds_s: Option<u64>,
) -> Value {
    if !supervisor.team_settings().tools {
        return error_result("Team tools are turned off in Settings > Worker chats.");
    }
    let need = |key: &str| {
        text_arg(args, key)
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| format!("{name} needs \"{key}\""))
    };
    let answer: Result<String, String> = match name {
        "agents_query" => match need("action") {
            Ok(action) => match action.trim() {
                "harnesses" => {
                    let harness = text_arg(args, "harness");
                    supervisor.team_harnesses(caller, harness.as_deref()).await
                }
                "list" => supervisor.team_list(caller),
                "read" => match need("agent") {
                    Ok(agent) => supervisor.team_read(caller, &agent, page_arg(args)),
                    Err(e) => Err(e),
                },
                "wait" => {
                    let agent = text_arg(args, "agent");
                    let wait_mode = text_arg(args, "wait_mode");
                    supervisor
                        .team_wait(
                            caller,
                            Some(supervisor.wait_seconds(
                                caller,
                                number_arg(args, "timeout_s").map(|n| n as u64),
                                holds_s,
                            )),
                            agent.as_deref(),
                            wait_mode.as_deref(),
                            outside_turn,
                        )
                        .await
                }
                "diff" => match need("agent") {
                    Ok(agent) => {
                        let ask = DiffAsk {
                            stat: args.get("stat").and_then(Value::as_bool).unwrap_or(false),
                            path: text_arg(args, "path"),
                            page: number_arg(args, "page"),
                        };
                        supervisor.team_diff(caller, &agent, ask).await
                    }
                    Err(e) => Err(e),
                },
                "machines" => supervisor.team_machines(caller).await,
                other => Err(format!("unknown agents_query action \"{other}\"")),
            },
            Err(e) => Err(e),
        },
        "agents_act" => match need("action") {
            Ok(action) => match action.trim() {
                "spawn" => {
                    let request = SpawnRequest {
                        harness: text_arg(args, "harness").unwrap_or_default(),
                        brief: text_arg(args, "brief").unwrap_or_default(),
                        title: text_arg(args, "title"),
                        model: text_arg(args, "model"),
                        effort: text_arg(args, "effort"),
                        permission: text_arg(args, "permission"),
                        workspace: text_arg(args, "workspace"),
                        branch: text_arg(args, "branch"),
                        base_branch: text_arg(args, "base_branch"),
                        start_id: text_arg(args, "start_id"),
                        machine: text_arg(args, "machine"),
                    };
                    supervisor.team_spawn(caller, request).await
                }
                "message" => match (need("agent"), need("text")) {
                    (Ok(agent), Ok(text)) => {
                        let mode = text_arg(args, "mode");
                        supervisor
                            .team_message(caller, &agent, &text, mode.as_deref())
                            .await
                    }
                    (Err(e), _) | (_, Err(e)) => Err(e),
                },
                "interrupt" => match need("agent") {
                    Ok(agent) => supervisor.team_interrupt(caller, &agent).await,
                    Err(e) => Err(e),
                },
                "resume" => match need("agent") {
                    Ok(agent) => supervisor.team_resume(caller, &agent).await,
                    Err(e) => Err(e),
                },
                "stop" => match need("agent") {
                    Ok(agent) => supervisor.team_stop(caller, &agent).await,
                    Err(e) => Err(e),
                },
                "stop_all" => supervisor.team_stop_all(caller).await,
                "clean" => match need("agent") {
                    Ok(agent) => {
                        let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
                        supervisor.team_clean(caller, &agent, force).await
                    }
                    Err(e) => Err(e),
                },
                "report" => match need("text") {
                    Ok(text) => {
                        supervisor
                            .team_report(caller, &text, text_arg(args, "status").as_deref())
                            .await
                    }
                    Err(e) => Err(e),
                },
                other => Err(format!("unknown agents_act action \"{other}\"")),
            },
            Err(e) => Err(e),
        },
        "agents_harnesses" => {
            let harness = text_arg(args, "harness");
            supervisor.team_harnesses(caller, harness.as_deref()).await
        }
        "agents_spawn" => {
            let request = SpawnRequest {
                harness: text_arg(args, "harness").unwrap_or_default(),
                brief: text_arg(args, "brief").unwrap_or_default(),
                title: text_arg(args, "title"),
                model: text_arg(args, "model"),
                effort: text_arg(args, "effort"),
                permission: text_arg(args, "permission"),
                workspace: text_arg(args, "workspace"),
                branch: text_arg(args, "branch"),
                base_branch: text_arg(args, "base_branch"),
                start_id: text_arg(args, "start_id"),
                machine: text_arg(args, "machine"),
            };
            supervisor.team_spawn(caller, request).await
        }
        "agents_list" => supervisor.team_list(caller),
        "agents_read" => match need("agent") {
            Ok(agent) => supervisor.team_read(caller, &agent, page_arg(args)),
            Err(e) => Err(e),
        },
        "agents_wait" => {
            let agent = text_arg(args, "agent");
            let wait_mode = text_arg(args, "wait_mode");
            supervisor
                .team_wait(
                    caller,
                    Some(supervisor.wait_seconds(
                        caller,
                        number_arg(args, "timeout_s").map(|n| n as u64),
                        holds_s,
                    )),
                    agent.as_deref(),
                    wait_mode.as_deref(),
                    outside_turn,
                )
                .await
        }
        "agents_report" => match need("text") {
            Ok(text) => {
                supervisor
                    .team_report(caller, &text, text_arg(args, "status").as_deref())
                    .await
            }
            Err(e) => Err(e),
        },
        "agents_message" => match (need("agent"), need("text")) {
            (Ok(agent), Ok(text)) => {
                let mode = text_arg(args, "mode");
                supervisor
                    .team_message(caller, &agent, &text, mode.as_deref())
                    .await
            }
            (Err(e), _) | (_, Err(e)) => Err(e),
        },
        "agents_stop" => match need("agent") {
            Ok(agent) => supervisor.team_stop(caller, &agent).await,
            Err(e) => Err(e),
        },
        other => Err(format!("there is no tool named {other}")),
    };
    match answer {
        Ok(text) => text_result(text),
        Err(text) => error_result(&text),
    }
}

// ---- routes ----

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/agents/settings", get(get_settings).post(post_settings))
        .route("/sessions/{id}/agents/tools", get(tool_list))
        .route("/sessions/{id}/agents/call", post(call_tool))
        .route("/sessions/{id}/team/stop", post(stop_team))
        .route("/sessions/{id}/team/diff/{worker_id}", get(diff_worker))
        .route("/sessions/{id}/team/clean/{worker_id}", post(clean_worker))
}

fn bad(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

/// What the user lets teams do.
async fn get_settings(State(app): State<Arc<App>>) -> Response {
    Json(app.supervisor.team_settings()).into_response()
}

/// A change to those: `{name: value}`, a null putting one back to its default.
async fn post_settings(
    State(app): State<Arc<App>>,
    Json(patch): Json<serde_json::Map<String, Value>>,
) -> Response {
    match app.supervisor.change_team_settings(&patch) {
        Ok(settings) => Json(settings).into_response(),
        Err(err) => bad(StatusCode::UNPROCESSABLE_ENTITY, &err.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct ToolListQuery {
    /// Everything the listing leaves out, for the schema lookup.
    #[serde(default)]
    detail: bool,
    /// The same said in each tool's own schema, for a list whose tools cost
    /// nothing until they are loaded.
    #[serde(default)]
    full: bool,
}

/// The team tools one chat's MCP server lists: none where the user turned
/// them off, and only the ones that chat can use. `?detail=true` answers
/// the same tools in full, for the schema lookup.
async fn tool_list(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<ToolListQuery>,
) -> Response {
    let Some(session) = SessionId::parse(&id) else {
        return bad(StatusCode::BAD_REQUEST, "bad session id");
    };
    let compact = app.supervisor.team_settings().compact_tools;
    let offer = app.supervisor.team_offer(&session);
    let tools = if query.detail {
        detailed_listing(offer, compact)
    } else if query.full {
        full_listing(offer, compact)
    } else {
        listing_for(offer, compact)
    };
    Json(json!({"tools": tools})).into_response()
}

#[derive(Deserialize)]
struct CallBody {
    name: String,
    #[serde(default)]
    arguments: Value,
    /// Set by a caller that is not the chat's own agent (`rma-cli team` in
    /// a terminal or a script).
    #[serde(default)]
    outside_turn: bool,
    /// How long, in seconds, the caller keeps this request open: a wait may
    /// then take longer than one an older client would give up on.
    #[serde(default)]
    holds_s: Option<u64>,
}

/// One of a chat's team tools (OpenRemote's MCP server calls this for the
/// chat's agent). Always answers an MCP tool result.
async fn call_tool(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CallBody>,
) -> Response {
    let Some(caller) = SessionId::parse(&id) else {
        return bad(StatusCode::BAD_REQUEST, "bad session id");
    };
    if app.supervisor.integration_level().is_direct() {
        return Json(json!({
            "content": [{"type": "text", "text": "Team tools are disabled in Direct mode."}],
            "isError": true
        }))
        .into_response();
    }
    Json(
        call(
            &app.supervisor,
            &caller,
            &body.name,
            &body.arguments,
            body.outside_turn,
            body.holds_s,
        )
        .await,
    )
    .into_response()
}

/// The console also sends a `request_id`, which is not needed: a repeated
/// stop finds its members down and changes nothing.
#[derive(Deserialize, Default)]
struct StopTeamBody {
    /// Stop the chat itself too, first.
    #[serde(default)]
    include_self: bool,
}

/// The user stops a chat's team: everything under it that runs, workers
/// still starting included, and the chat itself with `include_self`, roots
/// first (the team bar's Stop all, Stop everything, archive and delete).
/// No member stopped here reports "was stopped" to its lead. Answers how
/// many stopped and each member's outcome.
async fn stop_team(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    body: axum::body::Bytes,
) -> Response {
    let Some(lead) = SessionId::parse(&id) else {
        return bad(StatusCode::BAD_REQUEST, "bad session id");
    };
    // The body is optional: a console from before it sends none.
    let body = if body.is_empty() {
        StopTeamBody::default()
    } else {
        match serde_json::from_slice::<StopTeamBody>(&body) {
            Ok(body) => body,
            Err(e) => return bad(StatusCode::BAD_REQUEST, &format!("bad body: {e}")),
        }
    };
    if app.supervisor.session(&lead).is_err() {
        return bad(StatusCode::NOT_FOUND, "no such chat");
    }
    // On a task of its own: a stop cut off halfway would leave part of the
    // team running, and the client cannot tell which part.
    let supervisor = Arc::clone(&app.supervisor);
    let stop = tokio::spawn(async move {
        let stopped = supervisor.stop_tree(&lead, body.include_self).await;
        supervisor.auto_clean_soon(&lead);
        stopped
    });
    match stop.await {
        Ok(stopped) => Json(json!({
            "stopped": stopped.stopped(),
            "members": stopped.members,
        }))
        .into_response(),
        Err(e) => bad(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the stop ended early: {e}"),
        ),
    }
}

#[derive(Deserialize)]
struct DiffQuery {
    #[serde(default)]
    stat: bool,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    page: Option<usize>,
}

async fn diff_worker(
    State(app): State<Arc<App>>,
    AxumPath((id, worker_id)): AxumPath<(String, String)>,
    Query(query): Query<DiffQuery>,
) -> Response {
    let (Some(lead), Some(worker)) = (SessionId::parse(&id), SessionId::parse(&worker_id)) else {
        return bad(StatusCode::BAD_REQUEST, "bad session id");
    };
    let ask = DiffAsk {
        stat: query.stat,
        path: query.path,
        page: query.page,
    };
    match app.supervisor.worker_diff(&lead, &worker, ask).await {
        Ok(value) => Json(value).into_response(),
        Err(err) => bad(StatusCode::CONFLICT, &err.to_string()),
    }
}

#[derive(Deserialize, Default)]
struct CleanBody {
    /// Discard work in the worktree that is on no branch.
    #[serde(default)]
    force: bool,
}

/// Remove a worker's worktree. A refusal the caller can act on carries a
/// `code`: `uncommitted_changes` (work no branch holds, or a worktree git
/// could not read) is answered by asking again with `force`. `uncommitted`
/// counts changes when git could, `unreachable` counts commits on a detached
/// HEAD, and `repositories` names those inside the worktree.
async fn clean_worker(
    State(app): State<Arc<App>>,
    AxumPath((id, worker_id)): AxumPath<(String, String)>,
    body: axum::body::Bytes,
) -> Response {
    let (Some(lead), Some(worker)) = (SessionId::parse(&id), SessionId::parse(&worker_id)) else {
        return bad(StatusCode::BAD_REQUEST, "bad session id");
    };
    // The body is optional: a client from before `force` sends none.
    let force = serde_json::from_slice::<CleanBody>(&body)
        .map(|b| b.force)
        .unwrap_or_default();
    match app
        .supervisor
        .clean_worker_worktree(&lead, &worker, force)
        .await
    {
        Ok(value) => Json(value).into_response(),
        Err(err) => {
            let mut answer = json!({"error": err.message()});
            if let Some(code) = err.code() {
                answer["code"] = json!(code);
            }
            if let Some(changes) = err.uncommitted() {
                answer["uncommitted"] = json!(changes);
            }
            if let Some(commits) = err.unreachable() {
                answer["unreachable"] = json!(commits);
            }
            if !err.inside().is_empty() {
                answer["repositories"] = json!(err.inside());
            }
            (StatusCode::CONFLICT, Json(answer)).into_response()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn every_tool_lists_with_a_schema_and_the_reading_ones_are_named_for_claude() {
        for tool in TOOLS {
            assert_eq!(
                tool.listing()["inputSchema"]["type"],
                "object",
                "{}",
                tool.name
            );
            assert!(tool.name.starts_with("agents_"));
        }
        let reading = reading_tool_names("openremote");
        assert!(reading.contains(&"mcp__openremote__agents_wait".to_string()));
        assert!(reading.contains(&"mcp__openremote__agents_report".to_string()));
        for acting in ["agents_spawn", "agents_message", "agents_stop"] {
            assert!(!reading.contains(&format!("mcp__openremote__{acting}")));
        }
    }

    #[test]
    fn the_classic_tools_list_every_argument_they_take() {
        let properties = |name: &str| {
            TOOLS.iter().find(|t| t.name == name).unwrap().listing()["inputSchema"]["properties"]
                .clone()
        };
        let spawn = properties("agents_spawn");
        for key in [
            "harness",
            "brief",
            "title",
            "model",
            "effort",
            "permission",
            "workspace",
            "branch",
            "base_branch",
            "start_id",
            "machine",
        ] {
            assert!(spawn.get(key).is_some(), "agents_spawn lists no {key}");
        }
        assert_eq!(spawn["workspace"]["enum"], json!(["inherit", "worktree"]));
        let wait = properties("agents_wait");
        for key in ["timeout_s", "agent", "wait_mode"] {
            assert!(wait.get(key).is_some(), "agents_wait lists no {key}");
        }
        assert_eq!(wait["wait_mode"]["enum"], json!(["any", "all"]));
    }

    #[test]
    fn a_number_is_read_however_an_app_sends_it() {
        let read = |value: Value| number_arg(&json!({"timeout_s": value}), "timeout_s");
        for value in [
            json!(10),
            json!(10.0),
            json!("10"),
            json!(" 10 "),
            json!("10.0"),
        ] {
            assert_eq!(read(value.clone()), Some(10), "{value}");
        }
        for value in [
            json!(10.5),
            json!(-1),
            json!("soon"),
            json!("inf"),
            json!(null),
        ] {
            assert_eq!(read(value.clone()), None, "{value}");
        }
        assert_eq!(number_arg(&json!({}), "timeout_s"), None);
    }

    #[test]
    fn a_chat_is_offered_only_the_tools_it_can_use() {
        let names = |offer| -> Vec<String> {
            listing_for(offer, false)
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        let compact_names = |offer| -> Vec<String> {
            listing_for(offer, true)
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect()
        };
        let lead = names(Offer {
            spawn: true,
            manage: true,
            ..Offer::default()
        });
        assert!(lead.contains(&"agents_spawn".to_string()));
        assert!(!lead.contains(&"agents_report".to_string()));
        assert_eq!(
            compact_names(Offer {
                spawn: true,
                manage: true,
                ..Offer::default()
            }),
            ["agents_query", "agents_act"]
        );
        // A worker at the bottom of a team can only report up.
        assert_eq!(
            names(Offer {
                report: true,
                ..Offer::default()
            }),
            ["agents_report"]
        );
        assert_eq!(
            compact_names(Offer {
                report: true,
                ..Offer::default()
            }),
            ["agents_report"]
        );
        // A worker that can also lead keeps its own note tool beside the
        // pair: it only reads, so a note never waits for an approval.
        assert_eq!(
            compact_names(Offer {
                spawn: true,
                manage: true,
                report: true,
                ..Offer::default()
            }),
            ["agents_query", "agents_act", "agents_report"]
        );
        assert!(names(Offer::default()).is_empty());
        assert!(compact_names(Offer::default()).is_empty());
        let managing: Vec<&str> = TOOLS
            .iter()
            .map(|t| t.name)
            .filter(|n| manages(n))
            .collect();
        assert_eq!(
            managing,
            [
                "agents_list",
                "agents_read",
                "agents_wait",
                "agents_message",
                "agents_stop"
            ]
        );
    }

    /// Every team tool named in a text, like `agents_act` in
    /// `agents_act(action:"stop")`.
    pub(crate) fn tools_named(text: &str) -> Vec<String> {
        text.match_indices("agents_")
            .map(|(at, _)| {
                text[at..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect()
            })
            .collect()
    }

    /// The names of the tools a chat with `offer` is listed.
    pub(crate) fn listed(offer: Offer, compact: bool) -> Vec<String> {
        listing_for(offer, compact)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn the_schema_lookup_has_every_action_and_the_words_of_every_argument() {
        let lead = Offer {
            spawn: true,
            manage: true,
            ..Offer::default()
        };
        let detailed = detailed_listing(lead, true);
        for (name, actions) in [("agents_query", QUERY_ACTIONS), ("agents_act", ACT_ACTIONS)] {
            let tool = detailed.iter().find(|t| t["name"] == name).unwrap();
            for action in actions {
                assert!(tool["actions"][action].is_string(), "{name} {action}");
            }
        }
        let act = detailed.iter().find(|t| t["name"] == "agents_act").unwrap();
        assert!(
            act["inputSchema"]["properties"]["start_id"]["description"]
                .as_str()
                .unwrap()
                .starts_with("Retry key")
        );
        let spawn = detailed
            .iter()
            .find(|t| t["name"] == "agents_spawn")
            .unwrap();
        assert_eq!(spawn["call_as"], "agents_act(action:\"spawn\")");
        // Without the lookup, the same is in what MCP lists of a tool.
        let full = full_listing(lead, true);
        assert_eq!(full.len(), 2, "no tool the App cannot call");
        for (tool, actions) in full.iter().zip([QUERY_ACTIONS, ACT_ACTIONS]) {
            let props = tool["inputSchema"]["properties"].as_object().unwrap();
            let said = props["action"]["description"].as_str().unwrap();
            for action in actions {
                assert!(said.lines().any(|l| l.starts_with(&format!("{action}: "))));
            }
            assert!(tool.get("actions").is_none());
            let agent = props["agent"]["description"].as_str().unwrap();
            assert!(agent.contains("agents_query list"), "{agent}");
        }
        // The listing a request pays for stays as it was.
        assert_eq!(listing_for(lead, true).len(), 2);
        assert_eq!(detailed_listing(lead, false), listing_for(lead, false));
    }

    #[test]
    fn an_action_is_named_by_a_tool_the_chat_is_listed() {
        let lead = Offer {
            spawn: true,
            manage: true,
            report: true,
            sideways: true,
            ..Offer::default()
        };
        for compact in [true, false] {
            let listed = listed(lead, compact);
            for action in [
                "harnesses",
                "spawn",
                "list",
                "read",
                "wait",
                "message",
                "stop",
                "report",
                "interrupt",
                "resume",
                "clean",
                "diff",
                "machines",
            ] {
                let Some(how) = how_to(compact, action) else {
                    assert!(!compact, "{action} has no compact form");
                    continue;
                };
                for tool in tools_named(&how) {
                    assert!(listed.contains(&tool), "{how} in {listed:?}");
                }
            }
        }
        assert_eq!(
            how_to(true, "stop").as_deref(),
            Some("agents_act(action:\"stop\")")
        );
        assert_eq!(
            how_to(true, "wait").as_deref(),
            Some("agents_query(action:\"wait\")")
        );
        assert_eq!(how_to(false, "stop").as_deref(), Some("agents_stop"));
        assert_eq!(how_to(false, "resume"), None);
    }
}
