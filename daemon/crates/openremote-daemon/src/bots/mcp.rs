//! Self-scoped Bot MCP tool schemas and dispatcher.
//!
//! Every call is bound to one fixed `bot_id` in [`BotMcpContext`] so a bot can
//! never read or mutate another bot's `SOUL.md`, `MEMORY.md`, or schedules.
//! Runtime [`BriefConstraints`] are strictly enforced here as well as when
//! advertising tool schemas:
//! - `LookAround` refuses all write and external-send tools (read-only only).
//! - `MemoryUpkeep` refuses every tool (text-only consolidation).
//! - `MemoryMode::HarnessNative` refuses `MEMORY.md` write tools so OpenRemote
//!   does not fight the App's native auto-memory.

use openremote_bots::{
    ArtifactBundle, ArtifactError, ArtifactKind, AuditEvent, BotConfig, BotError, BotVisibility,
    BriefConstraints, BriefMode, ConnectorKind, CredentialKind, ExactEditOp, Goal, HandoffEnvelope,
    InitiatorKind, JsonPatchOp, MAX_HANDOFF_HOPS, MEMORY_PAGE_BYTES, MEMORY_READ_TOOL, MemoryMode,
    MemoryView, RoutineError, check_handoff_hop, may_replace_memory, memory_fingerprint,
    memory_page, normalize_handle, now_ms,
};
use openremote_core::SessionId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use uuid::Uuid;

use super::{BotActivityEntry, BotQuestion, BotsState, HandoffDispatchRequest};
use crate::browser::tools::takes_by;
use crate::ledger::Stretch;

const DEFAULT_SEARCH_LIMIT: usize = 20;
const MAX_SEARCH_LIMIT: usize = 100;
const MAX_SUGGESTED_REPLIES: usize = 8;
/// How much of an artifact one read answers with, in characters.
const ARTIFACT_READ_CHARS: usize = 32_000;
/// The bot tools that only read. A chat runs them without asking.
pub(crate) const READING_TOOLS: [&str; 6] = [
    MEMORY_READ_TOOL,
    "bot_memory_search",
    "bot_schedule_list",
    "list_routines",
    "artifact_read",
    "artifact_list",
];
/// The bot tools a chat is listed in short, their arguments by name only: the
/// ones a bot seldom needs whose schemas are long. `rma_tool_schema` has the
/// whole of each, and so has the answer to a wrong call.
pub(crate) const SHORT_TOOLS: &[&str] = &[
    "bot_memory_search",
    "manage_memory",
    "create_routine",
    "artifact_read",
    "artifact_create",
    "artifact_edit",
    "artifact_patch",
];
/// Arguments a tool of `SHORT_TOOLS` takes without listing them.
const UNLISTED_ARGUMENTS: &[(&str, &str)] = &[
    // RMA fills in the chat itself.
    ("artifact_create", "session_id"),
    ("manage_memory", "content"),
    ("manage_memory", "interactive_person"),
];
/// What `artifact_create` takes as content, listed with every request: enough
/// to be right the first time, since a refused call sends it all again. The
/// refusal has the rest (`ArtifactKind::shape`).
const CONTENT_BY_KIND: &str = "document {markdown}, slides {slides: [{layout: title|content, title, body, bullets}]}, dashboard {datasets: {name: [row]}, widgets: [{title, kind: chart|table, dataset}]}, sheet {sheets: [{name, columns, rows}]}, diagram {format: mermaid|svg, source}, page {files: {index.html}}";
const NON_ENUMERATING_DELEGATION_MSG: &str =
    "Target bot is unavailable or not granted for delegation";

/// Scoped execution context provided by the daemon for one bot turn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BotMcpContext {
    pub bot_id: String,
    /// The chat the call comes from: answers and results go back there.
    pub session_id: Option<String>,
    /// Where that chat's conversation is, for what its agent still remembers.
    pub stretch: Stretch,
    pub mode: BriefMode,
    pub actor: Option<String>,
    pub connector: Option<ConnectorKind>,
}

impl BotMcpContext {
    /// Creates an interactive MCP context scoped to `bot_id`.
    pub fn interactive(bot_id: impl Into<String>) -> Self {
        Self {
            bot_id: bot_id.into(),
            session_id: None,
            stretch: Stretch::default(),
            mode: BriefMode::Interactive,
            actor: None,
            connector: None,
        }
    }

    /// Creates a scoped MCP context with an explicit [`BriefMode`].
    pub fn with_mode(bot_id: impl Into<String>, mode: BriefMode) -> Self {
        Self {
            bot_id: bot_id.into(),
            session_id: None,
            stretch: Stretch::default(),
            mode,
            actor: None,
            connector: None,
        }
    }
}

/// Optional capability gates controlling staged extended Bot MCP tools in
/// [`tool_schemas_for_bot`] without bloating the baseline [`tool_schemas`]
/// token budget.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BotToolGates {
    pub has_delegation: bool,
    pub enable_artifacts: bool,
    pub enable_routines: bool,
    pub enable_memory_v2: bool,
}

/// Errors returned by [`dispatch_tool`] and [`dispatch_tool_async`].
#[derive(Debug, Error)]
pub enum McpToolError {
    #[error("unknown bot tool '{0}'")]
    UnknownTool(String),
    #[error("tool '{tool}' is blocked in '{mode}' mode: {reason}")]
    BlockedByMode {
        tool: String,
        mode: &'static str,
        reason: &'static str,
    },
    #[error("tool '{0}' is disabled because memory is managed natively by the selected App")]
    NativeMemoryMode(String),
    #[error("invalid arguments for '{tool}': {detail}")]
    InvalidArgs { tool: String, detail: String },
    #[error(
        "nothing was saved: this chat has not seen all of MEMORY.md as it is now, and replacing it would delete the rest. Read it with bot_memory_read from offset {from} until all_seen is true, then update it again"
    )]
    MemoryUnseen { from: usize },
    #[error("delegation refused: {0}")]
    DelegationRefused(String),
    #[error("tool execution failed: {0}")]
    ToolFailed(String),
    #[error(transparent)]
    Bot(#[from] BotError),
    #[error(transparent)]
    Routine(#[from] RoutineError),
    #[error(transparent)]
    Artifact(#[from] ArtifactError),
}

#[derive(Deserialize)]
struct MemoryAppendArgs {
    entry: String,
}

#[derive(Deserialize)]
struct MemoryUpdateArgs {
    content: String,
}

#[derive(Deserialize)]
struct MemoryReadArgs {
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
struct MemorySearchArgs {
    query: String,
    #[serde(default)]
    max_results: Option<usize>,
}

#[derive(Deserialize)]
struct AskUserArgs {
    question: String,
    #[serde(default)]
    suggested_replies: Vec<String>,
}

#[derive(Deserialize)]
struct HandoffArgs {
    target_bot_handle: String,
    item_id: String,
    note: String,
    #[serde(default)]
    current_hops: u8,
    #[serde(default)]
    chain: Vec<String>,
}

#[derive(Deserialize)]
struct AsyncHandoffArgs {
    #[serde(default)]
    target_bot_id: Option<String>,
    #[serde(default)]
    target_bot_handle: Option<String>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    item_id: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    current_hops: u8,
    #[serde(default)]
    chain: Vec<String>,
    #[serde(default)]
    parent_session_id: Option<String>,
}

#[derive(Deserialize)]
struct ManageMemoryArgs {
    #[serde(default)]
    fact: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    user_message: Option<String>,
    #[serde(default)]
    source_app_id: Option<String>,
    #[serde(default)]
    interactive_person: Option<bool>,
}

#[derive(Deserialize)]
struct CreateRoutineArgs {
    name: String,
    instruction: String,
    cron_5: String,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    target_session_id: Option<String>,
    #[serde(default)]
    goal_id: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct CompleteGoalArgs {
    goal_id: String,
}

#[derive(Deserialize)]
struct ArtifactCreateArgs {
    kind: ArtifactKind,
    title: String,
    content: Value,
    #[serde(default)]
    session_id: Option<String>,
}

#[derive(Deserialize)]
struct ArtifactReadArgs {
    artifact_id: String,
    #[serde(default)]
    version: Option<u32>,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    history: bool,
}

#[derive(Deserialize)]
struct ArtifactEditArgs {
    artifact_id: String,
    if_version: u32,
    edits: Vec<ExactEditOp>,
}

#[derive(Deserialize)]
struct ArtifactPatchArgs {
    artifact_id: String,
    if_version: u32,
    ops: Vec<JsonPatchOp>,
}

#[derive(Deserialize)]
struct ArtifactListArgs {
    #[serde(default)]
    mine_only: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct MemorySearchHit {
    line: usize,
    text: String,
}

/// Lists the baseline compact MCP tool schemas allowed under `constraints`.
///
/// Even though disallowed tools are omitted here, [`dispatch_tool`] enforces
/// the same constraints directly so callers cannot invoke hidden tools by name.
pub fn tool_schemas(constraints: BriefConstraints) -> Vec<Value> {
    if !constraints.allow_tools {
        return Vec::new();
    }

    let mut tools = Vec::new();
    if constraints.allow_writes && constraints.memory_included {
        tools.push(json!({
            "name": "bot_memory_append",
            "description": "Add one lasting fact to your MEMORY.md.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entry": { "type": "string" }
                },
                "required": ["entry"]
            }
        }));
        tools.push(json!({
            "name": "bot_memory_update",
            "description": "Replace all of your MEMORY.md, once you have read it all.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "content": { "type": "string" }
                },
                "required": ["content"]
            }
        }));
    }

    if constraints.memory_included {
        tools.push(json!({
            "name": MEMORY_READ_TOOL,
            "description": "Read your MEMORY.md. A long one goes on at next_offset.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "offset": { "type": "integer" }
                }
            }
        }));
    }

    tools.push(json!({
        "name": "bot_memory_search",
        "description": "Find lines of your MEMORY.md by text.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": { "type": "string" },
                "max_results": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_SEARCH_LIMIT,
                    "description": "Default: 20."
                }
            },
            "required": ["query"]
        }
    }));

    tools.push(json!({
        "name": "bot_schedule_list",
        "description": "List your schedules and automations.",
        "inputSchema": {
            "type": "object",
            "properties": {}
        }
    }));

    if constraints.allow_external_sends {
        tools.push(json!({
            "name": "ask_person",
            "description": "Ask the owner a question. The answer comes here later as a message: end your turn if you need it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "suggested_replies": {
                        "type": "array",
                        "items": { "type": "string" },
                        "maxItems": MAX_SUGGESTED_REPLIES
                    }
                },
                "required": ["question"]
            }
        }));
    }

    mark_reading(&mut tools);
    tools
}

/// Lists the baseline Bot MCP tools plus staged extended tools enabled by
/// [`BotToolGates`] while honoring [`BriefConstraints`].
pub fn tool_schemas_for_bot(constraints: BriefConstraints, gates: BotToolGates) -> Vec<Value> {
    if !constraints.allow_tools {
        return Vec::new();
    }

    let mut tools = tool_schemas(constraints);

    if constraints.allow_external_sends && gates.has_delegation {
        tools.push(json!({
            "name": "message_bot",
            "description": "Hand a task to another bot you may delegate to. Its result comes here later, as a message.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target_bot_id": { "type": "string", "description": "Its id or @handle." },
                    "message": { "type": "string", "description": "The whole task: the bot knows nothing of this chat." },
                    "item_id": { "type": "string", "description": "What it is about, like a PR." }
                },
                "required": ["target_bot_id", "message"]
            }
        }));
    }

    if gates.enable_memory_v2 && constraints.allow_writes && constraints.memory_included {
        tools.push(json!({
            "name": "manage_memory",
            "description": "Propose a fact; the owner reviews it unless user_message quotes their request to remember it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fact": { "type": "string", "description": "One fact." },
                    "user_message": { "type": "string", "description": "The owner's request to remember it, word for word." },
                    "source_app_id": { "type": "string", "description": "Only for a fact from another App. The owner always reviews it." }
                },
                "required": ["fact"]
            }
        }));
    }

    if gates.enable_routines {
        // `list_routines` answers for it. A call by its name still works.
        tools.retain(|tool| tool["name"] != "bot_schedule_list");
        tools.push(json!({
            "name": "list_routines",
            "description": "List your routines, goals, check-ins and automations.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }));
        if constraints.allow_writes {
            tools.push(json!({
                "name": "create_routine",
                "description": "Schedule a routine, 15 minutes apart or more, in UTC by default.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "instruction": { "type": "string" },
                        "cron_5": { "type": "string", "description": "5-field cron expression." },
                        "timezone": { "type": "string" },
                        "target_session_id": { "type": "string", "description": "A chat of yours it goes on in." },
                        "goal_id": { "type": "string" },
                        "enabled": { "type": "boolean" }
                    },
                    "required": ["name", "instruction", "cron_5"]
                }
            }));
            tools.push(json!({
                "name": "complete_goal",
                "description": "Complete one of your goals. Pauses routines made only for it. Also ends a routine of yours that says when it ends.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "goal_id": { "type": "string" }
                    },
                    "required": ["goal_id"]
                }
            }));
        }
    }

    if gates.enable_artifacts {
        tools.push(json!({
            "name": "artifact_read",
            "description": "Read an artifact. A long one goes on at next_offset.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "artifact_id": { "type": "string" },
                    "version": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "history": { "type": "boolean", "description": "Also list its versions and comments." }
                },
                "required": ["artifact_id"]
            }
        }));
        tools.push(json!({
            "name": "artifact_list",
            "description": "List your artifacts; mine_only false: everyone's.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mine_only": { "type": "boolean" }
                }
            }
        }));
        if constraints.allow_writes {
            tools.push(json!({
                "name": "artifact_create",
                "description": "Create an artifact.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        // Its choices are said once, with what each holds.
                        "kind": { "type": "string" },
                        "title": { "type": "string" },
                        "content": { "type": "object", "description": CONTENT_BY_KIND }
                    },
                    "required": ["kind", "title", "content"]
                }
            }));
            tools.push(json!({
                "name": "artifact_edit",
                "description": "Edit an artifact at version if_version; each old_text must match once.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "artifact_id": { "type": "string" },
                        "if_version": { "type": "integer", "minimum": 1 },
                        "edits": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "old_text": { "type": "string" },
                                    "new_text": { "type": "string" }
                                },
                                "required": ["old_text", "new_text"]
                            }
                        }
                    },
                    "required": ["artifact_id", "if_version", "edits"]
                }
            }));
            tools.push(json!({
                "name": "artifact_patch",
                "description": "JSON Patch (RFC 6902) an artifact at version if_version.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "artifact_id": { "type": "string" },
                        "if_version": { "type": "integer", "minimum": 1 },
                        "ops": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "op": { "type": "string", "enum": ["add", "replace", "remove"] },
                                    "path": { "type": "string" },
                                    "value": {}
                                },
                                "required": ["op", "path"]
                            }
                        }
                    },
                    "required": ["artifact_id", "if_version", "ops"]
                }
            }));
        }
    }

    mark_reading(&mut tools);
    tools
}

/// The tools a chat of the bot `config` lists in `mode`: what its App is told
/// it has, and what its brief may name.
pub(crate) fn tools_of_a_chat(config: &BotConfig, mode: BriefMode) -> Vec<Value> {
    let gates = BotToolGates {
        has_delegation: !config.delegation_bot_ids.is_empty(),
        enable_artifacts: true,
        enable_routines: true,
        enable_memory_v2: config.memory_mode == MemoryMode::Openremote,
    };
    tool_schemas_for_bot(BriefConstraints::for_mode(mode, config.memory_mode), gates)
}

/// Say of each tool that only reads that it does.
fn mark_reading(tools: &mut [Value]) {
    for tool in tools {
        if tool["name"]
            .as_str()
            .is_some_and(|name| READING_TOOLS.contains(&name))
        {
            tool["annotations"] = json!({ "readOnlyHint": true });
        }
    }
}

/// The whole schema of a bot tool, by its name.
fn schema_of(tool_name: &str) -> Option<Value> {
    tool_schemas_for_bot(
        BriefConstraints::for_mode(BriefMode::Interactive, MemoryMode::Openremote),
        BotToolGates {
            has_delegation: true,
            enable_artifacts: true,
            enable_routines: true,
            enable_memory_v2: true,
        },
    )
    .into_iter()
    .find(|tool| tool["name"] == tool_name)
    .map(|mut tool| tool["inputSchema"].take())
}

/// The arguments of a call as the tool takes them. A tool listed in short
/// says nothing of their kinds, so an App may send a number or a list as
/// text: that is read as what it says.
pub(crate) fn typed_arguments(tool_name: &str, mut args: Value) -> Value {
    if !SHORT_TOOLS.contains(&tool_name) {
        return args;
    }
    let schema = schema_of(tool_name).unwrap_or_default();
    for (key, value) in args.as_object_mut().into_iter().flatten() {
        let Some(read) = value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text.trim()).ok())
        else {
            continue;
        };
        let fits = match schema["properties"][key]["type"].as_str() {
            Some("integer") => read.is_u64(),
            Some("boolean") => read.is_boolean(),
            Some("array") => read.is_array(),
            Some("object") => read.is_object(),
            _ => false,
        };
        if fits {
            *value = read;
        }
    }
    args
}

/// Refuses a call to a tool listed in short that leaves out an argument it
/// needs or has one it does not take, with the ones it takes.
fn require_known_arguments(tool_name: &str, args: &Value) -> Result<(), McpToolError> {
    if !SHORT_TOOLS.contains(&tool_name) {
        return Ok(());
    }
    let schema = schema_of(tool_name).unwrap_or_default();
    let refuse = |why: String| {
        Err(McpToolError::InvalidArgs {
            tool: tool_name.to_string(),
            detail: format!("{why}. {}", takes_by(tool_name, &schema)),
        })
    };
    for key in args.as_object().into_iter().flatten().map(|(key, _)| key) {
        if schema["properties"].get(key).is_none()
            && !UNLISTED_ARGUMENTS.contains(&(tool_name, key.as_str()))
        {
            return refuse(format!("there is no argument '{key}'"));
        }
    }
    for key in schema["required"].as_array().into_iter().flatten() {
        let key = key.as_str().unwrap_or_default();
        // The earlier name of a fact.
        let given = args.get(key).is_some()
            || (tool_name == "manage_memory" && args.get("content").is_some());
        if !given {
            return refuse(format!("'{key}' is needed"));
        }
    }
    Ok(())
}

/// Refuses a call that could not run even with the owner's leave, so that no
/// approval is asked for, or spent, on it.
pub(crate) fn check_before_asking(
    state: &BotsState,
    ctx: &BotMcpContext,
    tool_name: &str,
    args: &Value,
) -> Result<(), McpToolError> {
    require_known_arguments(tool_name, args)?;
    if tool_name == "bot_memory_update" {
        let config = state.store.get_bot(&ctx.bot_id)?;
        require_openremote_memory(tool_name, config.memory_mode)?;
        require_memory_seen(state, ctx, &state.store.read_memory(&ctx.bot_id)?)?;
    }
    Ok(())
}

fn chat_of(ctx: &BotMcpContext) -> Option<SessionId> {
    ctx.session_id.as_deref().and_then(SessionId::parse)
}

/// The chat a call names, only when it is one of the bot's own: what is sent
/// to a chat runs with that chat's permission and in its folder.
fn own_chat(
    state: &BotsState,
    ctx: &BotMcpContext,
    tool: &str,
    named: Option<String>,
) -> Result<Option<String>, McpToolError> {
    let Some(named) = named.filter(|named| !named.trim().is_empty()) else {
        return Ok(None);
    };
    let chat = SessionId::parse(named.trim());
    let of = chat.and_then(|chat| state.runtime_bridge()?.bot_of_chat(&chat));
    if of.as_ref() == Some(&ctx.bot_id) {
        return Ok(chat.map(|chat| chat.to_string()));
    }
    Err(McpToolError::InvalidArgs {
        tool: tool.to_string(),
        detail: format!("'{named}' is not a chat of yours"),
    })
}

/// A bot kept to its folder changes only the artifacts it made: another's may
/// be what someone, or a bot without the limit, acts on.
fn may_change(
    state: &BotsState,
    config: &BotConfig,
    tool: &str,
    artifact: &str,
) -> Result<(), McpToolError> {
    if !config.isolated_computer {
        return Ok(());
    }
    let made_by = state.artifacts.get(artifact)?.meta.bot_id;
    if made_by.as_ref() == Some(&config.id) {
        return Ok(());
    }
    Err(McpToolError::InvalidArgs {
        tool: tool.to_string(),
        detail: "you are limited to your folder and to the artifacts you made".to_string(),
    })
}

/// `MEMORY.md` is replaced whole, so only by a chat that knows all of it.
fn require_memory_seen(
    state: &BotsState,
    ctx: &BotMcpContext,
    memory: &str,
) -> Result<(), McpToolError> {
    let view = chat_of(ctx).map(|chat| state.memory_views.of(&chat, &ctx.stretch));
    if memory.trim().is_empty() || may_replace_memory(memory, view.as_ref()) {
        return Ok(());
    }
    let from = view.and_then(|view| view.first_unseen(memory)).unwrap_or(0);
    Err(McpToolError::MemoryUnseen { from })
}

/// The chat read or wrote some of the memory.
fn note_memory(state: &BotsState, ctx: &BotMcpContext, change: impl FnOnce(&mut MemoryView)) {
    if let Some(chat) = chat_of(ctx) {
        let stretch = ctx.stretch.clone();
        state.memory_views.change(&chat, stretch, change);
    }
}

/// Dispatches one self-scoped baseline Bot MCP tool call synchronously against
/// `state` while enforcing [`BriefConstraints`] derived from the bot's mode and
/// `memory_mode`.
pub fn dispatch_tool(
    state: &BotsState,
    ctx: &BotMcpContext,
    tool_name: &str,
    args: Value,
) -> Result<Value, McpToolError> {
    let config = state.store.get_bot(&ctx.bot_id)?;
    let constraints = BriefConstraints::for_mode(ctx.mode, config.memory_mode);

    if !constraints.allow_tools {
        return Err(McpToolError::BlockedByMode {
            tool: tool_name.to_string(),
            mode: ctx.mode.as_str(),
            reason: "all tools are disabled during tool-free Memory Upkeep turns",
        });
    }

    match tool_name {
        "bot_memory_append" => {
            require_write(tool_name, ctx.mode, constraints)?;
            require_openremote_memory(tool_name, config.memory_mode)?;
            let parsed: MemoryAppendArgs = parse_args(tool_name, args)?;
            if parsed.entry.trim().is_empty() {
                return Err(McpToolError::InvalidArgs {
                    tool: tool_name.to_string(),
                    detail: "entry cannot be empty".to_string(),
                });
            }
            let added = state.store.append_to_memory(&ctx.bot_id, &parsed.entry)?;
            note_memory(state, ctx, |view| {
                view.note_append(&added.before, &added.after);
            });
            let snapshot = added.snapshot;
            log_mcp_activity(
                state,
                ctx,
                "mcp.bot_memory_append",
                format!("Appended entry to MEMORY.md (snapshot {})", snapshot.id),
            )?;
            Ok(json!({
                "ok": true,
                "bot_id": ctx.bot_id,
                "snapshot": snapshot,
            }))
        }
        "bot_memory_update" => {
            require_write(tool_name, ctx.mode, constraints)?;
            require_openremote_memory(tool_name, config.memory_mode)?;
            let parsed: MemoryUpdateArgs = parse_args(tool_name, args)?;
            let current = state.store.read_memory(&ctx.bot_id)?;
            require_memory_seen(state, ctx, &current)?;
            let snapshot = state
                .store
                .replace_memory_if_unchanged(
                    &ctx.bot_id,
                    &parsed.content,
                    &memory_fingerprint(&current),
                )?
                // Someone wrote to it this very moment.
                .ok_or(McpToolError::MemoryUnseen { from: 0 })?;
            note_memory(state, ctx, |view| {
                *view = MemoryView::of_whole(&parsed.content);
            });
            log_mcp_activity(
                state,
                ctx,
                "mcp.bot_memory_update",
                format!("Updated MEMORY.md (snapshot {})", snapshot.id),
            )?;
            Ok(json!({
                "ok": true,
                "bot_id": ctx.bot_id,
                "snapshot": snapshot,
            }))
        }
        MEMORY_READ_TOOL => {
            let parsed: MemoryReadArgs = parse_args(tool_name, args)?;
            let memory = state.store.read_memory(&ctx.bot_id)?;
            let page = memory_page(&memory, parsed.offset, MEMORY_PAGE_BYTES);
            let mut all_seen = false;
            note_memory(state, ctx, |view| {
                view.note_page(&page);
                all_seen = view.is_whole(&memory);
            });
            Ok(json!({
                "text": page.text,
                "offset": page.start,
                "total_bytes": page.total_bytes,
                "next_offset": page.next_offset,
                "all_seen": all_seen,
            }))
        }
        "bot_memory_search" => {
            let parsed: MemorySearchArgs = parse_args(tool_name, args)?;
            let needle = parsed.query.trim().to_ascii_lowercase();
            if needle.is_empty() {
                return Err(McpToolError::InvalidArgs {
                    tool: tool_name.to_string(),
                    detail: "query cannot be empty".to_string(),
                });
            }
            let limit = parsed
                .max_results
                .unwrap_or(DEFAULT_SEARCH_LIMIT)
                .clamp(1, MAX_SEARCH_LIMIT);
            let content = state.store.read_memory(&ctx.bot_id)?;
            let mut matches = Vec::new();
            let mut truncated = false;
            for (idx, line) in content.lines().enumerate() {
                if line.to_ascii_lowercase().contains(&needle) {
                    if matches.len() >= limit {
                        truncated = true;
                        break;
                    }
                    matches.push(MemorySearchHit {
                        line: idx + 1,
                        text: line.to_string(),
                    });
                }
            }
            Ok(json!({
                "bot_id": ctx.bot_id,
                "query": parsed.query,
                "matches": matches,
                "truncated": truncated,
            }))
        }
        "bot_schedule_list" => {
            let automations = state.store.read_automations(&ctx.bot_id)?;
            Ok(json!({
                "bot_id": ctx.bot_id,
                "enabled": config.enabled,
                "paused": config.paused,
                "look_around_cron": config.look_around_cron,
                "memory_upkeep_cron": config.memory_upkeep_cron,
                "automations": automations,
            }))
        }
        "ask_person" | "bot_ask_user" => {
            require_send(tool_name, ctx.mode, constraints)?;
            let owner = config.owner_id.as_deref().or(ctx.actor.as_deref());
            ask_person(state, ctx, tool_name, owner.unwrap_or("local"), args)
        }
        "bot_handoff" => {
            require_send(tool_name, ctx.mode, constraints)?;
            let parsed: HandoffArgs = parse_args(tool_name, args)?;
            if parsed.item_id.trim().is_empty() {
                return Err(McpToolError::InvalidArgs {
                    tool: tool_name.to_string(),
                    detail: "item_id cannot be empty".to_string(),
                });
            }
            let envelope = build_handoff_envelope(
                &config.handle,
                &parsed.target_bot_handle,
                parsed.item_id.trim(),
                parsed.note.trim(),
                parsed.current_hops,
                &parsed.chain,
            )?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.bot_handoff",
                format!(
                    "Handed off '{}' to @{} (hop {}/{})",
                    envelope.item_id, envelope.target_bot, envelope.hops, MAX_HANDOFF_HOPS
                ),
            )?;
            Ok(json!({
                "ok": true,
                "remaining_hops": envelope.remaining_hops(),
                "handoff": envelope,
            }))
        }
        other => Err(McpToolError::UnknownTool(other.to_string())),
    }
}

/// Dispatches both baseline and extended parity Bot MCP tools asynchronously,
/// wiring live `BotRuntimeBridge` handoffs, delegation checks with
/// non-enumerating refusals, audited escalations, reviewed memory proposals,
/// routines/goals, and typed artifacts.
pub async fn dispatch_tool_async(
    state: &BotsState,
    ctx: &BotMcpContext,
    tool_name: &str,
    args: Value,
) -> Result<Value, McpToolError> {
    let config = state.store.get_bot(&ctx.bot_id)?;
    let constraints = BriefConstraints::for_mode(ctx.mode, config.memory_mode);

    if !constraints.allow_tools {
        return Err(McpToolError::BlockedByMode {
            tool: tool_name.to_string(),
            mode: ctx.mode.as_str(),
            reason: "all tools are disabled during tool-free Memory Upkeep turns",
        });
    }

    let owner_id = config
        .owner_id
        .as_deref()
        .or(ctx.actor.as_deref())
        .unwrap_or("local")
        .to_string();

    match tool_name {
        "message_bot" | "bot_handoff" => {
            require_send(tool_name, ctx.mode, constraints)?;
            let parsed: AsyncHandoffArgs = parse_args(tool_name, args)?;
            let raw_target = parsed
                .target_bot_id
                .or(parsed.target_bot_handle)
                .or(parsed.target)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| McpToolError::InvalidArgs {
                    tool: tool_name.to_string(),
                    detail: "target_bot_id or target_bot_handle is required".to_string(),
                })?;
            let message = parsed
                .message
                .or(parsed.note)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| McpToolError::InvalidArgs {
                    tool: tool_name.to_string(),
                    detail: "message or note cannot be empty".to_string(),
                })?;
            let item_id = parsed
                .item_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("handoff-{}", Uuid::new_v4().simple()));

            // The chat that calls is the one that hears the result.
            let parent_session_id = match &ctx.session_id {
                Some(chat) => Some(chat.clone()),
                None => own_chat(state, ctx, tool_name, parsed.parent_session_id)?,
            };
            let parent = parent_session_id.as_deref().and_then(SessionId::parse);

            // Resolve target across active non-deleted Bots by id or normalized handle.
            let target_norm = raw_target.trim_start_matches('@').to_ascii_lowercase();
            let active_bots = state.store.list_bots()?;
            let target_bot = active_bots
                .into_iter()
                .find(|b| b.id == raw_target || b.id == target_norm || b.handle == target_norm);

            // Self-handoff check before delegation allowlist.
            if let Some(ref target) = target_bot {
                if target.id == config.id {
                    return Err(McpToolError::Bot(BotError::SelfHandoff(
                        config.handle.clone(),
                    )));
                }
            }

            // Delegation authorization & visibility check (strictly non-enumerating!).
            let authorized_target = target_bot.filter(|t| {
                let visible =
                    t.visibility == BotVisibility::Public || t.owner_id == config.owner_id;
                visible && config.can_delegate_to(&t.id)
            });

            let Some(target) = authorized_target else {
                let _ = state.policy.record_audit(&AuditEvent {
                    id: format!("aud-{}", Uuid::new_v4().simple()),
                    timestamp_ms: now_ms(),
                    outcome: "refused".to_string(),
                    dry_run: false,
                    actor_id: owner_id.clone(),
                    bot_id: Some(ctx.bot_id.clone()),
                    session_id: parent_session_id.clone(),
                    run_id: None,
                    initiator_kind: InitiatorKind::Handoff,
                    initiator_id: Some(ctx.bot_id.clone()),
                    credential_kind: CredentialKind::Session,
                    surface: "governance".to_string(),
                    action: "agent.handoff_refused".to_string(),
                    target_summary: format!("Refused delegation from '{}' to target", ctx.bot_id),
                    matched_rule_id: None,
                });
                let _ = log_mcp_activity(
                    state,
                    ctx,
                    "agent.handoff_refused",
                    "Delegation refused: target unavailable or not in delegation list".to_string(),
                );
                return Err(McpToolError::DelegationRefused(
                    NON_ENUMERATING_DELEGATION_MSG.to_string(),
                ));
            };

            // Work it hands on would otherwise be done without its limit.
            if config.isolated_computer && !target.isolated_computer {
                return Err(McpToolError::DelegationRefused(format!(
                    "you are limited to your folder and @{} is not, so you can't hand it work",
                    target.handle
                )));
            }

            // How far down a line of handoffs this chat is was written when
            // it was handed its work. The call may only say it is further.
            let handed = parent.as_ref().and_then(|chat| state.loops.hops(chat));
            let (hops, chain) = match handed {
                Some(handed) if parsed.chain.is_empty() => (handed.hops, handed.chain),
                Some(handed) => (handed.hops, parsed.chain),
                None => (0, parsed.chain),
            };
            // Work done on another bot's result is as far down the line as
            // that bot was, until a person writes. Two bots that answer each
            // other come to an end that way.
            let bridge = state.runtime_bridge();
            let heard = match (&bridge, &parent) {
                (Some(bridge), Some(chat)) => bridge.heard_since_a_person(chat),
                _ => Vec::new(),
            };
            let heard = heard.iter().filter_map(|from| state.loops.hops(from));
            let hops = heard.map(|from| from.hops).fold(hops, u8::max);
            let envelope = build_handoff_envelope(
                &config.handle,
                &target.handle,
                &item_id,
                &message,
                hops.max(parsed.current_hops),
                &chain,
            )?;

            if let Some(bridge) = bridge {
                let req = HandoffDispatchRequest {
                    source_bot_id: ctx.bot_id.clone(),
                    target_bot_id: target.id.clone(),
                    item_id: envelope.item_id.clone(),
                    message: message.clone(),
                    hops: envelope.hops,
                    chain: envelope.chain.clone(),
                    actor: ctx.actor.clone().or_else(|| Some(owner_id.clone())),
                    parent_session_id,
                };
                let result = bridge
                    .execute_bot_handoff(req)
                    .await
                    .map_err(McpToolError::ToolFailed)?;
                let _ = state.policy.record_audit(&AuditEvent {
                    id: format!("aud-{}", Uuid::new_v4().simple()),
                    timestamp_ms: now_ms(),
                    outcome: "allowed".to_string(),
                    dry_run: false,
                    actor_id: owner_id,
                    bot_id: Some(ctx.bot_id.clone()),
                    session_id: Some(result.session_id.clone()),
                    run_id: None,
                    initiator_kind: InitiatorKind::Handoff,
                    initiator_id: Some(ctx.bot_id.clone()),
                    credential_kind: CredentialKind::Session,
                    surface: "governance".to_string(),
                    action: "agent.handoff".to_string(),
                    target_summary: format!(
                        "Delegated '{}' to '{}' (hop {}/{})",
                        envelope.item_id, target.id, envelope.hops, MAX_HANDOFF_HOPS
                    ),
                    matched_rule_id: None,
                });
                log_mcp_activity(
                    state,
                    ctx,
                    &format!("mcp.{tool_name}"),
                    format!(
                        "Dispatched handoff '{}' to @{} (session {}, hop {}/{})",
                        envelope.item_id,
                        envelope.target_bot,
                        result.session_id,
                        envelope.hops,
                        MAX_HANDOFF_HOPS
                    ),
                )?;
                Ok(json!({
                    "ok": true,
                    "dispatched": true,
                    "target_bot_id": target.id,
                    "session_id": result.session_id,
                    "status": result.status,
                    "remaining_hops": envelope.remaining_hops(),
                    "note": if parent.is_some() {
                        format!("{}. Its result comes to this chat as a message.", result.reply)
                    } else {
                        result.reply
                    },
                }))
            } else {
                log_mcp_activity(
                    state,
                    ctx,
                    &format!("mcp.{tool_name}"),
                    format!(
                        "Recorded handoff '{}' to @{} (hop {}/{}; runtime bridge offline)",
                        envelope.item_id, envelope.target_bot, envelope.hops, MAX_HANDOFF_HOPS
                    ),
                )?;
                Ok(json!({
                    "ok": true,
                    "dispatched": false,
                    "target_bot_id": target.id,
                    "remaining_hops": envelope.remaining_hops(),
                    "handoff": envelope,
                }))
            }
        }
        "manage_memory" => {
            require_write(tool_name, ctx.mode, constraints)?;
            require_openremote_memory(tool_name, config.memory_mode)?;
            let parsed: ManageMemoryArgs = parse_args(tool_name, args)?;
            let fact = parsed
                .fact
                .or(parsed.content)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| McpToolError::InvalidArgs {
                    tool: tool_name.to_string(),
                    detail: "fact cannot be empty".to_string(),
                })?;
            let interactive_person = parsed
                .interactive_person
                .unwrap_or(ctx.mode == BriefMode::Interactive && ctx.connector.is_none());
            let record = state.memory.propose_from_bot(
                &owner_id,
                &ctx.bot_id,
                &fact,
                interactive_person,
                parsed.user_message.as_deref(),
                parsed.source_app_id,
            )?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.manage_memory",
                format!("Recorded memory {} ({:?})", record.id, record.review_state),
            )?;
            Ok(json!({
                "ok": true,
                "memory": record,
            }))
        }
        "create_routine" => {
            require_write(tool_name, ctx.mode, constraints)?;
            let parsed: CreateRoutineArgs = parse_args(tool_name, args)?;
            let target = own_chat(state, ctx, tool_name, parsed.target_session_id)?;
            if let Some(goal) = &parsed.goal_id {
                let own = |g: &Goal| g.id == *goal && g.bot_id == ctx.bot_id;
                if !state.routines.list_goals()?.iter().any(own) {
                    return Err(McpToolError::Routine(RoutineError::NotFound(goal.clone())));
                }
            }
            let routine = state.routines.create_routine(
                &ctx.bot_id,
                owner_id,
                parsed.name,
                parsed.instruction,
                &parsed.cron_5,
                parsed
                    .timezone
                    .unwrap_or_else(|| openremote_bots::local_zone().name().to_string()),
                target,
                parsed.goal_id,
                parsed.enabled.unwrap_or(true),
            )?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.create_routine",
                format!("Created routine '{}' ({})", routine.name, routine.id),
            )?;
            Ok(json!({
                "ok": true,
                "routine": routine,
            }))
        }
        "list_routines" => {
            let routines = state.routines.list_routines()?;
            let mut rows = Vec::new();
            for row in state.routines.list_merged()? {
                if row.bot_id != ctx.bot_id {
                    continue;
                }
                let routine = routines.iter().find(|r| r.id == row.id);
                let mut row = serde_json::to_value(row).map_err(BotError::Json)?;
                if let Some(r) = routine {
                    row["cron_5"] = json!(r.cron_5);
                    row["timezone"] = json!(r.timezone);
                    row["goal_id"] = json!(r.goal_id);
                    row["target_session_id"] = json!(r.target_session_id);
                    row["last_run_status"] = json!(r.last_run_status);
                }
                if let Some(fields) = row.as_object_mut() {
                    fields.remove("bot_id");
                    fields.retain(|_, value| !value.is_null());
                }
                rows.push(row);
            }
            let mut listed = json!({ "routines": rows });
            let automations = state.store.read_automations(&ctx.bot_id)?;
            if !automations.is_empty() {
                listed["automations"] = json!(automations);
            }
            for (key, cron) in [
                ("look_around_cron", json!(config.look_around_cron)),
                ("memory_upkeep_cron", json!(config.memory_upkeep_cron)),
            ] {
                if !cron.is_null() {
                    listed[key] = cron;
                }
            }
            // Nothing of this runs while the bot is off or paused.
            if !config.enabled || config.paused {
                listed["paused"] = json!(true);
            }
            Ok(listed)
        }
        "complete_goal" => {
            require_write(tool_name, ctx.mode, constraints)?;
            let parsed: CompleteGoalArgs = parse_args(tool_name, args)?;
            // Enforce self-scoping: a Bot can only complete its own goal, or a
            // routine of its own that has an end.
            let ends = state.routines.list_routines()?.into_iter().any(|r| {
                let has_end = r.event.is_some_and(|event| event.until.is_some());
                r.id == parsed.goal_id && r.bot_id == ctx.bot_id && has_end
            });
            if ends {
                let routine = state.routines.complete_routine(&parsed.goal_id)?;
                let said = format!("Ended routine '{}'", routine.id);
                log_mcp_activity(state, ctx, "mcp.complete_goal", said)?;
                return Ok(json!({ "ok": true, "routine": routine }));
            }
            let owns_goal = state
                .routines
                .list_goals()?
                .iter()
                .any(|g| g.id == parsed.goal_id && g.bot_id == ctx.bot_id);
            if !owns_goal {
                return Err(McpToolError::Routine(RoutineError::NotFound(
                    parsed.goal_id,
                )));
            }
            let (goal, disabled_routines) = state.routines.complete_goal(&parsed.goal_id)?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.complete_goal",
                format!(
                    "Completed goal '{}' (disabled {} linked routine(s))",
                    goal.id,
                    disabled_routines.len()
                ),
            )?;
            Ok(json!({
                "ok": true,
                "goal": goal,
                "disabled_routines": disabled_routines,
            }))
        }
        "artifact_create" => {
            require_write(tool_name, ctx.mode, constraints)?;
            let parsed: ArtifactCreateArgs = parse_args(tool_name, args)?;
            let made_in = own_chat(state, ctx, tool_name, parsed.session_id)?;
            let bundle = state.artifacts.create(
                parsed.kind,
                parsed.title,
                owner_id,
                Some(ctx.bot_id.clone()),
                made_in,
                parsed.content,
            )?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.artifact_create",
                format!(
                    "Created {} artifact '{}' ({})",
                    bundle.meta.kind.as_str(),
                    bundle.meta.title,
                    bundle.meta.id
                ),
            )?;
            Ok(artifact_changed(&bundle))
        }
        "artifact_read" => {
            let parsed: ArtifactReadArgs = parse_args(tool_name, args)?;
            let mut bundle = state.artifacts.get(&parsed.artifact_id)?;
            if let Some(ver) = parsed.version {
                bundle.content = state.artifacts.get_version(&parsed.artifact_id, ver)?;
            }
            Ok(artifact_view(bundle, &parsed)?)
        }
        "artifact_edit" => {
            require_write(tool_name, ctx.mode, constraints)?;
            let parsed: ArtifactEditArgs = parse_args(tool_name, args)?;
            may_change(state, &config, tool_name, &parsed.artifact_id)?;
            let bundle = state.artifacts.edit(
                &parsed.artifact_id,
                parsed.if_version,
                &ctx.bot_id,
                &parsed.edits,
            )?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.artifact_edit",
                format!(
                    "Edited artifact '{}' -> v{}",
                    bundle.meta.id, bundle.meta.current_version
                ),
            )?;
            Ok(artifact_changed(&bundle))
        }
        "artifact_patch" => {
            require_write(tool_name, ctx.mode, constraints)?;
            let parsed: ArtifactPatchArgs = parse_args(tool_name, args)?;
            may_change(state, &config, tool_name, &parsed.artifact_id)?;
            let bundle = state.artifacts.patch(
                &parsed.artifact_id,
                parsed.if_version,
                &ctx.bot_id,
                &parsed.ops,
            )?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.artifact_patch",
                format!(
                    "Patched artifact '{}' -> v{}",
                    bundle.meta.id, bundle.meta.current_version
                ),
            )?;
            Ok(artifact_changed(&bundle))
        }
        "artifact_list" => {
            let parsed: ArtifactListArgs = if args.is_null() {
                ArtifactListArgs { mine_only: None }
            } else {
                parse_args(tool_name, args)?
            };
            let mine_only = parsed.mine_only.unwrap_or(true);
            let mut items = state.artifacts.list()?;
            if mine_only {
                items.retain(|a| a.bot_id.as_deref() == Some(ctx.bot_id.as_str()));
            }
            Ok(json!({
                "bot_id": ctx.bot_id,
                "artifacts": items,
            }))
        }
        _ => dispatch_tool(state, ctx, tool_name, args),
    }
}

fn ask_person(
    state: &BotsState,
    ctx: &BotMcpContext,
    tool_name: &str,
    owner_id: &str,
    args: Value,
) -> Result<Value, McpToolError> {
    let parsed: AskUserArgs = parse_args(tool_name, args)?;
    let text = parsed.question.trim();
    if text.is_empty() {
        return Err(McpToolError::InvalidArgs {
            tool: tool_name.to_string(),
            detail: "question cannot be empty".to_string(),
        });
    }
    let replies: Vec<String> = parsed
        .suggested_replies
        .into_iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .take(MAX_SUGGESTED_REPLIES)
        .collect();
    let question = BotQuestion {
        id: format!("q-{}", Uuid::new_v4().simple()),
        bot_id: ctx.bot_id.clone(),
        question: text.to_string(),
        session_id: ctx.session_id.clone(),
        suggested_replies: replies,
        created_at: now_ms(),
        status: "open".to_string(),
        reply: None,
        action: None,
    };
    state.record_question(&question)?;
    let _ = state.policy.record_audit(&AuditEvent {
        id: format!("aud-{}", Uuid::new_v4().simple()),
        timestamp_ms: now_ms(),
        outcome: "asked".to_string(),
        dry_run: false,
        actor_id: owner_id.to_string(),
        bot_id: Some(ctx.bot_id.clone()),
        session_id: ctx.session_id.clone(),
        run_id: None,
        initiator_kind: if ctx.connector.is_some() {
            InitiatorKind::Responsibility
        } else {
            InitiatorKind::Person
        },
        initiator_id: Some(ctx.bot_id.clone()),
        credential_kind: CredentialKind::Session,
        surface: "governance".to_string(),
        action: "agent.escalated".to_string(),
        target_summary: question.question.clone(),
        matched_rule_id: None,
    });
    log_mcp_activity(
        state,
        ctx,
        &format!("mcp.{tool_name}"),
        format!("Asked the owner question {}", question.id),
    )?;
    let note = if ctx.session_id.is_some() {
        "The owner sees it now. Their answer comes to this chat as a message."
    } else {
        "The owner sees it now."
    };
    Ok(json!({
        "ok": true,
        "question": { "id": question.id, "status": question.status },
        "note": note,
    }))
}

/// What a bot hears of an artifact it changed: which one, and its version
/// now. It wrote the content itself.
fn artifact_changed(bundle: &ArtifactBundle) -> Value {
    json!({
        "ok": true,
        "artifact": { "meta": {
            "id": bundle.meta.id,
            "kind": bundle.meta.kind,
            "title": bundle.meta.title,
            "current_version": bundle.meta.current_version,
        } },
    })
}

/// An artifact as its content, or a part of it when that is long.
fn artifact_view(bundle: ArtifactBundle, args: &ArtifactReadArgs) -> Result<Value, BotError> {
    let mut artifact = json!({ "meta": bundle.meta });
    let whole = serde_json::to_string(&bundle.content)?;
    let length = whole.chars().count();
    if args.offset == 0 && length <= ARTIFACT_READ_CHARS {
        artifact["content"] = bundle.content;
    } else {
        let part: String = whole
            .chars()
            .skip(args.offset)
            .take(ARTIFACT_READ_CHARS)
            .collect();
        let end = args.offset.saturating_add(ARTIFACT_READ_CHARS);
        artifact["content_json_part"] = part.into();
        artifact["length"] = length.into();
        artifact["next_offset"] = (end < length).then_some(end).into();
    }
    if args.history {
        artifact["versions"] = serde_json::to_value(bundle.versions)?;
        artifact["comment_threads"] = serde_json::to_value(bundle.comment_threads)?;
    } else {
        artifact["version_count"] = bundle.versions.len().into();
        artifact["comment_thread_count"] = bundle.comment_threads.len().into();
    }
    Ok(json!({ "ok": true, "artifact": artifact }))
}

fn build_handoff_envelope(
    from_handle: &str,
    target_handle: &str,
    item_id: &str,
    note: &str,
    current_hops: u8,
    existing_chain: &[String],
) -> Result<HandoffEnvelope, McpToolError> {
    if current_hops == 0 && existing_chain.is_empty() {
        Ok(HandoffEnvelope::start(
            item_id,
            from_handle,
            target_handle,
            note,
        )?)
    } else {
        let target = normalize_handle(target_handle)?;
        if target == from_handle {
            return Err(McpToolError::Bot(BotError::SelfHandoff(target)));
        }
        let next_hops = check_handoff_hop(current_hops)?;
        let mut chain = if existing_chain.is_empty() {
            vec![from_handle.to_string()]
        } else {
            existing_chain
                .iter()
                .map(|h| normalize_handle(h))
                .collect::<Result<Vec<_>, _>>()?
        };
        if chain.last().map(String::as_str) != Some(from_handle) {
            chain.push(from_handle.to_string());
        }
        chain.push(target.clone());
        Ok(HandoffEnvelope {
            item_id: item_id.to_string(),
            from_bot: from_handle.to_string(),
            target_bot: target,
            note: note.to_string(),
            hops: next_hops,
            chain,
        })
    }
}

fn require_write(
    tool: &str,
    mode: BriefMode,
    constraints: BriefConstraints,
) -> Result<(), McpToolError> {
    if !constraints.allow_writes {
        return Err(McpToolError::BlockedByMode {
            tool: tool.to_string(),
            mode: mode.as_str(),
            reason: "write tools are refused in read-only mode",
        });
    }
    Ok(())
}

fn require_send(
    tool: &str,
    mode: BriefMode,
    constraints: BriefConstraints,
) -> Result<(), McpToolError> {
    if !constraints.allow_external_sends {
        return Err(McpToolError::BlockedByMode {
            tool: tool.to_string(),
            mode: mode.as_str(),
            reason: "send and escalation tools are refused in read-only mode",
        });
    }
    Ok(())
}

fn require_openremote_memory(tool: &str, mode: MemoryMode) -> Result<(), McpToolError> {
    if mode == MemoryMode::HarnessNative {
        return Err(McpToolError::NativeMemoryMode(tool.to_string()));
    }
    Ok(())
}

fn parse_args<T: serde::de::DeserializeOwned>(tool: &str, args: Value) -> Result<T, McpToolError> {
    serde_json::from_value(args).map_err(|err| McpToolError::InvalidArgs {
        tool: tool.to_string(),
        detail: match schema_of(tool) {
            Some(schema) => format!("{err}. {}", takes_by(tool, &schema)),
            None => err.to_string(),
        },
    })
}

fn log_mcp_activity(
    state: &BotsState,
    ctx: &BotMcpContext,
    action: &str,
    summary: String,
) -> Result<(), BotError> {
    let mut entry = BotActivityEntry::new(&ctx.bot_id, action, summary);
    entry.actor = ctx.actor.clone();
    entry.connector = ctx.connector;
    state.record_activity(&entry)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use futures_util::future::BoxFuture;
    use openremote_bots::{AuditQuery, BotAutomationSpec, BotConfig, MemoryReviewState};
    use tempfile::TempDir;

    use super::*;
    use crate::bots::{
        BotRuntimeBridge, HandoffDispatchResult, ScheduledTurnRequest, WebhookTurnRequest,
    };

    fn setup_state() -> (TempDir, BotsState) {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let mut cfg = BotConfig::new("review-bot", "PR Reviewer", "reviewer", "claude").unwrap();
        cfg.look_around_cron = Some("0 */4 * * 1-5".to_string());
        cfg.memory_upkeep_cron = Some("0 3 * * *".to_string());
        state
            .store
            .create_bot(&cfg, "# Soul", "# Memory\n- Default branch is main.\n")
            .unwrap();
        state
            .store
            .write_automations(
                "review-bot",
                &[BotAutomationSpec {
                    id: "morning".to_string(),
                    name: "Morning sweep".to_string(),
                    trigger_type: "cron".to_string(),
                    schedule_or_event: "0 8 * * 1-5".to_string(),
                    prompt: "Check PRs".to_string(),
                    paused: true,
                }],
            )
            .unwrap();
        (tmp, state)
    }

    /// What is sent to a chat runs with its permission, so a bot names only
    /// its own: a routine in the owner's full-access chat was a way out.
    #[tokio::test]
    async fn a_bot_names_no_chat_and_no_goal_but_its_own() {
        let (_tmp, state) = setup_state();
        let ctx = BotMcpContext::interactive("review-bot");
        let (own, others, nobodys) = (SessionId::new(), SessionId::new(), SessionId::new());
        let bridge = Arc::new(MockBridge {
            handoffs: Mutex::new(Vec::new()),
            chats: vec![(own, "review-bot"), (others, "sec-bot")],
        });
        let routine = |chat: &str| {
            json!({ "name": "Run", "instruction": "Run it", "cron_5": "0 * * * *",
                    "target_session_id": chat })
        };
        let page = |chat: &str| {
            json!({ "kind": "document", "title": "Notes", "content": { "markdown": "Hi" },
                    "session_id": chat })
        };
        // Nothing can say whose chat it is yet.
        let early = routine(&own.to_string());
        let early = dispatch_tool_async(&state, &ctx, "create_routine", early).await;
        assert!(early.is_err());
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);

        for chat in [others.to_string(), nobodys.to_string(), "../x".into()] {
            for (tool, args) in [
                ("create_routine", routine(&chat)),
                ("artifact_create", page(&chat)),
            ] {
                let refused = dispatch_tool_async(&state, &ctx, tool, args).await;
                let refused = refused.unwrap_err().to_string();
                assert!(refused.contains("not a chat of yours"), "{tool}: {refused}");
            }
        }
        assert!(state.routines.list_routines().unwrap().is_empty());
        assert!(state.artifacts.list().unwrap().is_empty());
        let made = dispatch_tool_async(&state, &ctx, "create_routine", routine(&own.to_string()));
        assert_eq!(
            made.await.unwrap()["routine"]["target_session_id"],
            own.to_string()
        );

        let goals = &state.routines;
        let theirs = goals
            .create_goal(
                "sec-bot", "local", "Audit", "Audit", None, false, false, None,
            )
            .unwrap();
        let linked = json!({ "name": "Run", "instruction": "Run it", "cron_5": "0 * * * *",
                             "goal_id": theirs.id });
        let linked = dispatch_tool_async(&state, &ctx, "create_routine", linked).await;
        assert!(matches!(
            linked,
            Err(McpToolError::Routine(RoutineError::NotFound(_)))
        ));

        // Kept to its folder, it changes only the artifacts it made.
        let content = json!({ "markdown": "Hi" });
        let kind = ArtifactKind::Document;
        let made = |bot: &str| {
            let bot = Some(bot.to_string());
            let bundle = state
                .artifacts
                .create(kind, "Notes", "local", bot, None, content.clone());
            bundle.unwrap().meta.id
        };
        let mut config = state.store.get_bot("review-bot").unwrap();
        for (limited, by, may) in [
            (false, "sec-bot", true),
            (true, "sec-bot", false),
            (true, "review-bot", true),
        ] {
            config.isolated_computer = limited;
            let id = made(by);
            assert_eq!(
                may_change(&state, &config, "artifact_edit", &id).is_ok(),
                may
            );
        }

        // An answer is sent to the chat that asked, never to one it names.
        let peer = BotConfig::new("sec-bot", "Security", "sec-scout", "claude").unwrap();
        state.store.create_bot(&peer, "", "").unwrap();
        let mut config = state.store.get_bot("review-bot").unwrap();
        config.delegation_bot_ids.push("sec-bot".into());
        state.store.save_bot(&config).unwrap();
        let ask = json!({ "target_bot_id": "sec-bot", "message": "Look",
                          "parent_session_id": others.to_string() });
        let refused = dispatch_tool_async(&state, &ctx, "message_bot", ask).await;
        assert!(refused.is_err());
        assert!(bridge.handoffs.lock().unwrap().is_empty());
    }

    struct MockBridge {
        handoffs: Mutex<Vec<HandoffDispatchRequest>>,
        chats: Vec<(SessionId, &'static str)>,
    }

    impl BotRuntimeBridge for MockBridge {
        fn bot_of_chat(&self, chat: &SessionId) -> Option<String> {
            let of = self.chats.iter().find(|(id, _)| id == chat)?;
            Some(of.1.to_string())
        }

        fn execute_bot_handoff<'a>(
            &'a self,
            req: HandoffDispatchRequest,
        ) -> BoxFuture<'a, Result<HandoffDispatchResult, String>> {
            Box::pin(async move {
                self.handoffs.lock().unwrap().push(req.clone());
                Ok(HandoffDispatchResult {
                    session_id: format!("sess-{}", req.target_bot_id),
                    reply: format!("Handled {} for {}", req.item_id, req.source_bot_id),
                    status: "completed".to_string(),
                })
            })
        }

        fn trigger_scheduled_turn<'a>(
            &'a self,
            _req: ScheduledTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move { Ok("sess-sched".to_string()) })
        }

        fn trigger_webhook_turn<'a>(
            &'a self,
            _req: WebhookTurnRequest,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move { Ok("sess-hook".to_string()) })
        }

        fn cancel_handoff<'a>(&'a self, _bot_id: &'a str) -> BoxFuture<'a, Result<bool, String>> {
            Box::pin(async move { Ok(true) })
        }
    }

    #[test]
    fn tool_schemas_respect_brief_constraints() {
        let interactive = tool_schemas(BriefConstraints::for_mode(
            BriefMode::Interactive,
            MemoryMode::Openremote,
        ));
        assert_eq!(interactive.len(), 6);

        let native = tool_schemas(BriefConstraints::for_mode(
            BriefMode::Interactive,
            MemoryMode::HarnessNative,
        ));
        let native_names: Vec<&str> = native.iter().filter_map(|v| v["name"].as_str()).collect();
        assert!(!native_names.contains(&"bot_memory_append"));
        assert!(!native_names.contains(&"bot_memory_update"));
        assert!(!native_names.contains(&"bot_memory_read"));
        assert_eq!(native_names.len(), 3);

        let look_around = tool_schemas(BriefConstraints::for_mode(
            BriefMode::LookAround,
            MemoryMode::Openremote,
        ));
        let la_names: Vec<&str> = look_around
            .iter()
            .filter_map(|v| v["name"].as_str())
            .collect();
        assert_eq!(
            la_names,
            vec!["bot_memory_read", "bot_memory_search", "bot_schedule_list"]
        );

        let upkeep = tool_schemas(BriefConstraints::for_mode(
            BriefMode::MemoryUpkeep,
            MemoryMode::Openremote,
        ));
        assert!(upkeep.is_empty());

        // Staged extended schemas respect gates and constraints.
        let staged = tool_schemas_for_bot(
            BriefConstraints::for_mode(BriefMode::Interactive, MemoryMode::Openremote),
            BotToolGates {
                has_delegation: true,
                enable_artifacts: true,
                enable_routines: true,
                enable_memory_v2: true,
            },
        );
        let names: Vec<&str> = staged.iter().filter_map(|v| v["name"].as_str()).collect();
        for expected in [
            "message_bot",
            "ask_person",
            "manage_memory",
            "create_routine",
            "list_routines",
            "complete_goal",
            "artifact_create",
            "artifact_read",
            "artifact_edit",
            "artifact_patch",
            "artifact_list",
        ] {
            assert!(names.contains(&expected), "missing staged tool {expected}");
        }
        // The old names still work, and are not listed beside the new ones.
        for old in ["bot_ask_user", "bot_handoff", "bot_schedule_list"] {
            assert!(!names.contains(&old), "{old} is listed twice");
        }
        for tool in &staged {
            let name = tool["name"].as_str().unwrap();
            let reads = tool["annotations"]["readOnlyHint"] == true;
            assert_eq!(reads, READING_TOOLS.contains(&name), "{name}");
        }
    }

    #[test]
    fn dispatch_executes_memory_search_schedule_ask_and_enforces_handoff_hops() {
        let (_tmp, state) = setup_state();
        let ctx = BotMcpContext::interactive("review-bot");

        let append_res = dispatch_tool(
            &state,
            &ctx,
            "bot_memory_append",
            json!({ "entry": "- Auth uses Noise." }),
        )
        .unwrap();
        assert_eq!(append_res["snapshot"]["seq"], 1);

        let search = dispatch_tool(
            &state,
            &ctx,
            "bot_memory_search",
            json!({ "query": "noise" }),
        )
        .unwrap();
        assert_eq!(search["matches"].as_array().unwrap().len(), 1);
        assert_eq!(search["matches"][0]["line"], 3);

        let update_res = dispatch_tool(
            &state,
            &ctx,
            "bot_memory_update",
            json!({ "content": "# Consolidated\n- Main + Noise.\n" }),
        )
        .unwrap();
        assert_eq!(update_res["snapshot"]["seq"], 2);

        let schedules = dispatch_tool(&state, &ctx, "bot_schedule_list", json!({})).unwrap();
        assert_eq!(schedules["automations"].as_array().unwrap().len(), 1);

        let asked = dispatch_tool(
            &state,
            &ctx,
            "bot_ask_user",
            json!({
                "question": "Should I open a draft PR?",
                "suggested_replies": ["Yes", "Not yet"]
            }),
        )
        .unwrap();
        assert!(asked["question"]["id"].as_str().unwrap().starts_with("q-"));
        assert_eq!(state.list_questions("review-bot").unwrap().len(), 1);

        // Handoff hop 1 succeeds.
        let h1 = dispatch_tool(
            &state,
            &ctx,
            "bot_handoff",
            json!({
                "target_bot_handle": "@sec-scout",
                "item_id": "pr-42",
                "note": "Check auth diff"
            }),
        )
        .unwrap();
        assert_eq!(h1["handoff"]["hops"], 1);
        assert_eq!(h1["remaining_hops"], 2);

        // Handoff hop 3 succeeds; hop 4 is rejected.
        let h3 = dispatch_tool(
            &state,
            &ctx,
            "bot_handoff",
            json!({
                "target_bot_handle": "docs-sync",
                "item_id": "pr-42",
                "note": "Update README",
                "current_hops": 2,
                "chain": ["alpha", "beta", "reviewer"]
            }),
        )
        .unwrap();
        assert_eq!(h3["handoff"]["hops"], 3);
        assert_eq!(h3["remaining_hops"], 0);

        let h4 = dispatch_tool(
            &state,
            &ctx,
            "bot_handoff",
            json!({
                "target_bot_handle": "triager",
                "item_id": "pr-42",
                "note": "Too far",
                "current_hops": 3
            }),
        );
        assert!(matches!(
            h4,
            Err(McpToolError::Bot(BotError::HandoffHopLimitExceeded {
                hops: 4,
                max: 3
            }))
        ));
    }

    #[test]
    fn memory_is_replaced_only_by_a_chat_that_has_seen_all_of_it() {
        let (tmp, state) = setup_state();
        let chat = SessionId::new();
        let folder = openremote_core::store::session_dir(tmp.path(), &chat);
        std::fs::create_dir_all(folder).unwrap();
        let ctx = BotMcpContext {
            session_id: Some(chat.to_string()),
            ..BotMcpContext::interactive("review-bot")
        };
        let run = |tool: &str, args: Value| dispatch_tool(&state, &ctx, tool, args);
        let update = |content: &str| run("bot_memory_update", json!({ "content": content }));
        let unseen = |result: Result<Value, McpToolError>| match result {
            Err(McpToolError::MemoryUnseen { from }) => from,
            other => panic!("it should be refused: {other:?}"),
        };
        let memory = format!("# Memory\n{}- newest\n", "- fact\n".repeat(3_000));
        state.store.write_memory("review-bot", &memory).unwrap();
        assert_eq!(unseen(update("- gone")), 0);

        // The brief shows the opening and the newest part.
        let views = &state.memory_views;
        views.brief_written(&chat, ctx.stretch.clone(), Some(&memory));
        views.brief_arrived(&chat);
        let from = unseen(update("- gone"));
        assert!(from > 0);
        assert!(check_before_asking(&state, &ctx, "bot_memory_update", &json!({})).is_err());
        assert_eq!(state.store.read_memory("review-bot").unwrap(), memory);

        // Adding a fact is always allowed, and does not hide what was seen.
        run("bot_memory_append", json!({ "entry": "- mine" })).unwrap();
        assert_eq!(unseen(update("- gone")), from);
        let (mut offset, mut pages) = (from, 0);
        loop {
            let page = run("bot_memory_read", json!({ "offset": offset })).unwrap();
            assert!(page["text"].as_str().unwrap().len() <= MEMORY_PAGE_BYTES);
            pages += 1;
            if page["all_seen"] == true {
                break;
            }
            offset = page["next_offset"].as_u64().expect("there is more") as usize;
        }
        assert!(pages > 1);
        assert!(check_before_asking(&state, &ctx, "bot_memory_update", &json!({})).is_ok());
        update("- tidy\n").unwrap();
        // It knows what it wrote.
        update("- tidier\n").unwrap();

        // The owner's editor is free to write, and what it wrote is unseen,
        // however short.
        state.store.write_memory("review-bot", "- hers\n").unwrap();
        assert_eq!(unseen(update("- gone")), 0);
        let page = run("bot_memory_read", json!({})).unwrap();
        assert_eq!(page["text"], "- hers\n");
        assert_eq!(page["next_offset"], Value::Null);
        update("- hers\n- mine\n").unwrap();

        // The App shortened the conversation: what it read there is gone.
        let later = BotMcpContext {
            stretch: Stretch {
                compactions: 1,
                ..Stretch::default()
            },
            ..ctx.clone()
        };
        let again = json!({ "content": "- gone" });
        let refused = dispatch_tool(&state, &later, "bot_memory_update", again);
        assert_eq!(unseen(refused), 0);
        let empty = json!({ "content": "" });
        state.store.write_memory("review-bot", "").unwrap();
        dispatch_tool(&state, &later, "bot_memory_update", empty).unwrap();
    }

    #[test]
    fn dispatch_blocks_disallowed_tools_in_look_around_upkeep_and_native_memory() {
        let (_tmp, state) = setup_state();

        let la = BotMcpContext::with_mode("review-bot", BriefMode::LookAround);
        assert!(
            dispatch_tool(&state, &la, "bot_memory_search", json!({ "query": "main" })).is_ok()
        );
        assert!(dispatch_tool(&state, &la, "bot_schedule_list", json!({})).is_ok());
        assert!(dispatch_tool(&state, &la, "bot_memory_read", json!({})).is_ok());
        for forbidden in [
            ("bot_memory_append", json!({ "entry": "x" })),
            ("bot_memory_update", json!({ "content": "x" })),
            ("bot_ask_user", json!({ "question": "hi?" })),
            (
                "bot_handoff",
                json!({ "target_bot_handle": "other", "item_id": "1", "note": "n" }),
            ),
        ] {
            assert!(
                matches!(
                    dispatch_tool(&state, &la, forbidden.0, forbidden.1),
                    Err(McpToolError::BlockedByMode { .. })
                ),
                "expected LookAround to block {}",
                forbidden.0
            );
        }

        let upkeep = BotMcpContext::with_mode("review-bot", BriefMode::MemoryUpkeep);
        assert!(matches!(
            dispatch_tool(
                &state,
                &upkeep,
                "bot_memory_search",
                json!({ "query": "main" })
            ),
            Err(McpToolError::BlockedByMode { .. })
        ));
        assert!(matches!(
            dispatch_tool(&state, &upkeep, "bot_schedule_list", json!({})),
            Err(McpToolError::BlockedByMode { .. })
        ));

        // HarnessNative blocks MEMORY.md write tools even in Interactive mode.
        let mut cfg = state.store.get_bot("review-bot").unwrap();
        cfg.memory_mode = MemoryMode::HarnessNative;
        state.store.save_bot(&cfg).unwrap();
        let interactive = BotMcpContext::interactive("review-bot");
        assert!(matches!(
            dispatch_tool(
                &state,
                &interactive,
                "bot_memory_append",
                json!({ "entry": "x" })
            ),
            Err(McpToolError::NativeMemoryMode(_))
        ));
    }

    #[test]
    fn a_tool_listed_in_short_is_called_by_what_its_listing_says() {
        for name in SHORT_TOOLS {
            assert!(schema_of(name).is_some(), "{name}");
        }
        // Numbers and lists sent as text are read; text stays text.
        let sent = json!({
            "artifact_id": "7",
            "if_version": "2",
            "edits": "[{\"old_text\": \"1\", \"new_text\": \"2\"}]",
        });
        let read = typed_arguments("artifact_edit", sent);
        assert_eq!(
            read,
            json!({
                "artifact_id": "7",
                "if_version": 2,
                "edits": [{"old_text": "1", "new_text": "2"}],
            })
        );
        assert!(require_known_arguments("artifact_edit", &read).is_ok());

        let refused = |name: &str, args: Value| {
            require_known_arguments(name, &args)
                .unwrap_err()
                .to_string()
        };
        let missing = refused("artifact_edit", json!({"artifact_id": "a", "edits": []}));
        assert!(missing.contains("'if_version' is needed"), "{missing}");
        assert!(
            missing.contains("list of {old_text, new_text}, required"),
            "{missing}"
        );
        let unknown = refused("bot_memory_search", json!({"query": "x", "limit": 3}));
        assert!(
            unknown.contains("no argument 'limit'") && unknown.contains("max_results (integer)"),
            "{unknown}"
        );
        // What earlier releases took still passes.
        let old = json!({"content": "x", "interactive_person": true});
        assert!(require_known_arguments("manage_memory", &old).is_ok());
        let wrong = parse_args::<ArtifactReadArgs>("artifact_read", json!({"artifact_id": 1}));
        let wrong = wrong.err().unwrap().to_string();
        assert!(wrong.contains("artifact_read takes artifact_id"), "{wrong}");
    }

    #[tokio::test]
    async fn async_dispatch_runs_live_bridge_handoff_non_enumerating_refusal_memory_routines_and_artifacts()
     {
        let (_tmp, state) = setup_state();
        let peer = BotConfig::new("sec-bot", "Security Scout", "sec-scout", "claude").unwrap();
        state.store.create_bot(&peer, "# Security", "").unwrap();

        let bridge = Arc::new(MockBridge {
            handoffs: Mutex::new(Vec::new()),
            chats: Vec::new(),
        });
        state.set_runtime_bridge(Arc::clone(&bridge) as Arc<dyn BotRuntimeBridge>);

        let ctx = BotMcpContext::interactive("review-bot");

        // 1. Ungranted existing bot AND nonexistent bot return the EXACT SAME refusal message.
        let ungranted_err = dispatch_tool_async(
            &state,
            &ctx,
            "message_bot",
            json!({ "target_bot_id": "sec-bot", "message": "Audit PR #5" }),
        )
        .await
        .unwrap_err();
        let missing_err = dispatch_tool_async(
            &state,
            &ctx,
            "message_bot",
            json!({ "target_bot_id": "no-such-bot", "message": "Audit PR #5" }),
        )
        .await
        .unwrap_err();
        assert_eq!(ungranted_err.to_string(), missing_err.to_string());

        let audits = state.policy.query_audit(&AuditQuery::default()).unwrap();
        assert!(audits.iter().any(|e| e.action == "agent.handoff_refused"));

        // 2. Grant delegation and execute live bridge handoff.
        let mut cfg = state.store.get_bot("review-bot").unwrap();
        cfg.delegation_bot_ids.push("sec-bot".to_string());
        state.store.save_bot(&cfg).unwrap();

        let handed = dispatch_tool_async(
            &state,
            &ctx,
            "message_bot",
            json!({ "target_bot_id": "sec-bot", "item_id": "pr-5", "message": "Check auth" }),
        )
        .await
        .unwrap();
        assert_eq!(handed["dispatched"], true);
        assert_eq!(handed["session_id"], "sess-sec-bot");
        assert_eq!(bridge.handoffs.lock().unwrap().len(), 1);

        // A bot kept to its folder hands nothing to one that is not.
        cfg.isolated_computer = true;
        state.store.save_bot(&cfg).unwrap();
        let ask = json!({ "target_bot_id": "sec-bot", "message": "Write it for me" });
        let refused = dispatch_tool_async(&state, &ctx, "message_bot", ask.clone()).await;
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains("limited to your folder"), "{refused}");
        assert_eq!(bridge.handoffs.lock().unwrap().len(), 1);
        let mut peer = state.store.get_bot("sec-bot").unwrap();
        peer.isolated_computer = true;
        state.store.save_bot(&peer).unwrap();
        let both = dispatch_tool_async(&state, &ctx, "message_bot", ask).await;
        assert_eq!(both.unwrap()["dispatched"], true);
        bridge.handoffs.lock().unwrap().pop();
        cfg.isolated_computer = false;
        state.store.save_bot(&cfg).unwrap();

        // A chat that was handed its work is as far down the line as it was
        // told, whatever its model says, and cannot name another chat.
        let chat = SessionId::new();
        state
            .loops
            .set_hops(crate::bots::loops::Hops {
                chat,
                hops: MAX_HANDOFF_HOPS,
                chain: vec!["other".into(), "reviewer".into()],
            })
            .unwrap();
        let deep = BotMcpContext {
            session_id: Some(chat.to_string()),
            ..ctx.clone()
        };
        let too_far = dispatch_tool_async(
            &state,
            &deep,
            "bot_handoff",
            json!({ "target_bot_handle": "sec-scout", "item_id": "pr-5", "note": "Go",
                    "current_hops": 0, "parent_session_id": SessionId::new() }),
        )
        .await;
        assert!(matches!(
            too_far,
            Err(McpToolError::Bot(BotError::HandoffHopLimitExceeded { .. }))
        ));
        assert_eq!(bridge.handoffs.lock().unwrap().len(), 1);

        // 3. ask_person writes BotQuestion + agent.escalated audit.
        let esc = dispatch_tool_async(
            &state,
            &ctx,
            "ask_person",
            json!({ "question": "Approve release?" }),
        )
        .await
        .unwrap();
        assert_eq!(esc["question"]["status"], "open");
        // The old name asks the same way, and remembers the chat.
        dispatch_tool_async(&state, &deep, "bot_ask_user", json!({ "question": "Now?" }))
            .await
            .unwrap();
        let questions = state.list_questions("review-bot").unwrap();
        assert_eq!(questions.last().unwrap().session_id, deep.session_id);
        assert_eq!(questions[0].session_id, None);
        let audits = state.policy.query_audit(&AuditQuery::default()).unwrap();
        assert!(audits.iter().any(|e| e.action == "agent.escalated"));

        // 4. manage_memory enforces mandatory PendingReview gate unless explicit user remember.
        let pending = dispatch_tool_async(
            &state,
            &ctx,
            "manage_memory",
            json!({ "fact": "Team prefers squashing commits." }),
        )
        .await
        .unwrap();
        assert_eq!(
            serde_json::from_value::<MemoryReviewState>(pending["memory"]["review_state"].clone())
                .unwrap(),
            MemoryReviewState::PendingReview
        );

        // 5. create_routine, list_routines, and complete_goal.
        let goal = state
            .routines
            .create_goal(
                "review-bot",
                "local",
                "Zero flaky tests",
                "Watch CI until green",
                Some("3 consecutive green runs".to_string()),
                true,
                false,
                None,
            )
            .unwrap();
        let rt = dispatch_tool_async(
            &state,
            &ctx,
            "create_routine",
            json!({
                "name": "CI check",
                "instruction": "Check CI status",
                "cron_5": "0 * * * *",
                "goal_id": goal.id
            }),
        )
        .await
        .unwrap();
        let rt_id = rt["routine"]["id"].as_str().unwrap().to_string();
        let listed = dispatch_tool_async(&state, &ctx, "list_routines", json!({}))
            .await
            .unwrap();
        let rows = listed["routines"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == rt_id.as_str()).unwrap();
        assert_eq!(row["cron_5"], "0 * * * *");
        assert_eq!(row["goal_id"], goal.id.as_str());
        // One answer has all that is scheduled.
        assert_eq!(listed["automations"].as_array().unwrap().len(), 1);

        let completed =
            dispatch_tool_async(&state, &ctx, "complete_goal", json!({ "goal_id": goal.id }))
                .await
                .unwrap();
        assert_eq!(completed["disabled_routines"], json!([rt_id]));

        // A routine that says when it ends is ended the same way, one that
        // does not say so is no goal.
        let event = |until: Option<&str>| {
            state
                .routines
                .create_event_routine(openremote_bots::NewEventRoutine {
                    bot_id: "review-bot".into(),
                    owner_id: "local".into(),
                    name: "Checks".into(),
                    instruction: "Fix it".into(),
                    event: openremote_bots::RoutineEvent {
                        kind: openremote_bots::EventKind::ChatFinished,
                        repository: None,
                        only_tells: false,
                        until: until.map(str::to_string),
                    },
                    enabled: true,
                    replaces: None,
                })
                .unwrap()
                .id
        };
        let (ends, stays) = (event(Some("three green runs")), event(None));
        let end = |id: &str| json!({ "goal_id": id });
        let ended = dispatch_tool_async(&state, &ctx, "complete_goal", end(&ends))
            .await
            .unwrap();
        assert_eq!(ended["routine"]["enabled"], false);
        assert!(
            dispatch_tool_async(&state, &ctx, "complete_goal", end(&stays))
                .await
                .is_err()
        );

        // 6. Artifacts create, read, edit, patch, list.
        let created = dispatch_tool_async(
            &state,
            &ctx,
            "artifact_create",
            json!({
                "kind": "document",
                "title": "Release Notes",
                "content": { "markdown": "# v1\nInitial draft." }
            }),
        )
        .await
        .unwrap();
        let art_id = created["artifact"]["meta"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        assert!(created["artifact"].get("content").is_none(), "{created}");

        let edited = dispatch_tool_async(
            &state,
            &ctx,
            "artifact_edit",
            json!({
                "artifact_id": art_id,
                "if_version": 1,
                "edits": [{ "old_text": "Initial draft.", "new_text": "Ready to ship." }]
            }),
        )
        .await
        .unwrap();
        assert_eq!(edited["artifact"]["meta"]["current_version"], 2);

        let patched = dispatch_tool_async(
            &state,
            &ctx,
            "artifact_patch",
            json!({
                "artifact_id": art_id,
                "if_version": 2,
                "ops": [{ "op": "replace", "path": "/markdown", "value": "# v1\nShipped." }]
            }),
        )
        .await
        .unwrap();
        assert_eq!(patched["artifact"]["meta"]["current_version"], 3);

        let read_v1 = dispatch_tool_async(
            &state,
            &ctx,
            "artifact_read",
            json!({ "artifact_id": art_id, "version": 1 }),
        )
        .await
        .unwrap();
        assert_eq!(
            read_v1["artifact"]["content"]["markdown"],
            "# v1\nInitial draft."
        );
        assert_eq!(read_v1["artifact"]["version_count"], 3);
        assert!(read_v1["artifact"].get("versions").is_none());

        // A long one comes in parts that join to the whole.
        let long = "word ".repeat(10_000);
        let content = json!({ "markdown": long });
        let made = dispatch_tool_async(
            &state,
            &ctx,
            "artifact_create",
            json!({ "kind": "document", "title": "Long", "content": content }),
        )
        .await
        .unwrap();
        let long_id = made["artifact"]["meta"]["id"].clone();
        let (mut whole, mut offset) = (String::new(), json!(0));
        while !offset.is_null() {
            let part = dispatch_tool_async(
                &state,
                &ctx,
                "artifact_read",
                json!({ "artifact_id": long_id, "offset": offset }),
            )
            .await
            .unwrap();
            whole.push_str(part["artifact"]["content_json_part"].as_str().unwrap());
            offset = part["artifact"]["next_offset"].clone();
        }
        assert_eq!(serde_json::from_str::<Value>(&whole).unwrap(), content);

        let listed_arts = dispatch_tool_async(&state, &ctx, "artifact_list", json!({}))
            .await
            .unwrap();
        assert_eq!(listed_arts["artifacts"].as_array().unwrap().len(), 2);

        // A page's text on its own is a page. Anything unclear is refused
        // with what the kind takes.
        for content in [json!("<h1>Moon</h1>"), json!({ "html": "<h1>Moon</h1>" })] {
            let page = dispatch_tool_async(
                &state,
                &ctx,
                "artifact_create",
                json!({ "kind": "page", "title": "Moon", "content": content }),
            )
            .await
            .unwrap();
            let read = dispatch_tool_async(
                &state,
                &ctx,
                "artifact_read",
                json!({ "artifact_id": page["artifact"]["meta"]["id"] }),
            )
            .await
            .unwrap();
            assert_eq!(
                read["artifact"]["content"]["files"]["index.html"],
                "<h1>Moon</h1>"
            );
        }
        let refused = dispatch_tool_async(
            &state,
            &ctx,
            "artifact_create",
            json!({ "kind": "sheet", "title": "Costs", "content": { "rows": [] } }),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(refused.contains("{sheets: [{name, columns"), "{refused}");
    }
}
