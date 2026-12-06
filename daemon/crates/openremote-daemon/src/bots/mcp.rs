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
    BotError, BriefConstraints, BriefMode, ConnectorKind, HandoffEnvelope, MAX_HANDOFF_HOPS,
    MemoryMode, check_handoff_hop, normalize_handle, now_ms,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use uuid::Uuid;

use super::{BotActivityEntry, BotQuestion, BotsState};

const DEFAULT_SEARCH_LIMIT: usize = 20;
const MAX_SEARCH_LIMIT: usize = 100;
const MAX_SUGGESTED_REPLIES: usize = 8;

/// Scoped execution context provided by the daemon for one bot turn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BotMcpContext {
    pub bot_id: String,
    pub mode: BriefMode,
    pub actor: Option<String>,
    pub connector: Option<ConnectorKind>,
}

impl BotMcpContext {
    /// Creates an interactive MCP context scoped to `bot_id`.
    pub fn interactive(bot_id: impl Into<String>) -> Self {
        Self {
            bot_id: bot_id.into(),
            mode: BriefMode::Interactive,
            actor: None,
            connector: None,
        }
    }

    /// Creates a scoped MCP context with an explicit [`BriefMode`].
    pub fn with_mode(bot_id: impl Into<String>, mode: BriefMode) -> Self {
        Self {
            bot_id: bot_id.into(),
            mode,
            actor: None,
            connector: None,
        }
    }
}

/// Errors returned by [`dispatch_tool`].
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
    #[error(transparent)]
    Bot(#[from] BotError),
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct MemorySearchHit {
    line: usize,
    text: String,
}

/// Lists the MCP tool schemas allowed under `constraints`.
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
            "description": "Append one durable fact to this bot's MEMORY.md (snapshots the previous file first for 1-click Undo).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entry": {
                        "type": "string",
                        "description": "Markdown line or bullet to append to MEMORY.md."
                    }
                },
                "required": ["entry"],
                "additionalProperties": false
            }
        }));
        tools.push(json!({
            "name": "bot_memory_update",
            "description": "Replace this bot's MEMORY.md with updated Markdown (snapshots the previous file first for 1-click Undo).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "content": {
                        "type": "string",
                        "description": "Full Markdown document to write into MEMORY.md."
                    }
                },
                "required": ["content"],
                "additionalProperties": false
            }
        }));
    }

    tools.push(json!({
        "name": "bot_memory_search",
        "description": "Search this bot's MEMORY.md lines case-insensitively.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Text to search for inside MEMORY.md."
                },
                "max_results": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MAX_SEARCH_LIMIT,
                    "description": "Maximum matching lines to return (default 20)."
                }
            },
            "required": ["query"],
            "additionalProperties": false
        }
    }));

    tools.push(json!({
        "name": "bot_schedule_list",
        "description": "List this bot's background Look Around and Memory Upkeep schedules plus saved automations.",
        "inputSchema": {
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }
    }));

    if constraints.allow_external_sends {
        tools.push(json!({
            "name": "bot_ask_user",
            "description": "Post a question into the owner's Needs You inbox with optional quick-reply chips.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": {
                        "type": "string",
                        "description": "Question for the bot owner."
                    },
                    "suggested_replies": {
                        "type": "array",
                        "items": { "type": "string" },
                        "maxItems": MAX_SUGGESTED_REPLIES,
                        "description": "Optional short quick-reply choices."
                    }
                },
                "required": ["question"],
                "additionalProperties": false
            }
        }));
        tools.push(json!({
            "name": "bot_handoff",
            "description": "Hand off a work item to another bot handle (capped at 3 hops to prevent infinite loops).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target_bot_handle": {
                        "type": "string",
                        "description": "Handle of the target bot (with or without leading @)."
                    },
                    "item_id": {
                        "type": "string",
                        "description": "Identifier of the work item, PR, issue, or thread."
                    },
                    "note": {
                        "type": "string",
                        "description": "Concise context explaining what the target bot should do."
                    },
                    "current_hops": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": 255,
                        "description": "Number of hops already completed for this work item (default 0)."
                    },
                    "chain": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Existing bot handles in the handoff trail."
                    }
                },
                "required": ["target_bot_handle", "item_id", "note"],
                "additionalProperties": false
            }
        }));
    }

    tools
}

/// Dispatches one self-scoped Bot MCP tool call against `state` while enforcing
/// [`BriefConstraints`] derived from the bot's mode and `memory_mode`.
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
            let snapshot = state.store.append_memory(&ctx.bot_id, &parsed.entry)?;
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
            let snapshot = state.store.write_memory(&ctx.bot_id, &parsed.content)?;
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
        "bot_ask_user" => {
            require_send(tool_name, ctx.mode, constraints)?;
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
                suggested_replies: replies,
                created_at: now_ms(),
            };
            state.record_question(&question)?;
            log_mcp_activity(
                state,
                ctx,
                "mcp.bot_ask_user",
                format!("Queued question {} for owner", question.id),
            )?;
            Ok(json!({
                "ok": true,
                "question": question,
            }))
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
            let envelope = if parsed.current_hops == 0 && parsed.chain.is_empty() {
                HandoffEnvelope::start(
                    parsed.item_id.trim(),
                    &config.handle,
                    &parsed.target_bot_handle,
                    parsed.note.trim(),
                )?
            } else {
                let target = normalize_handle(&parsed.target_bot_handle)?;
                if target == config.handle {
                    return Err(McpToolError::Bot(BotError::SelfHandoff(target)));
                }
                let next_hops = check_handoff_hop(parsed.current_hops)?;
                let mut chain = if parsed.chain.is_empty() {
                    vec![config.handle.clone()]
                } else {
                    parsed
                        .chain
                        .iter()
                        .map(|h| normalize_handle(h))
                        .collect::<Result<Vec<_>, _>>()?
                };
                if chain.last().map(String::as_str) != Some(config.handle.as_str()) {
                    chain.push(config.handle.clone());
                }
                chain.push(target.clone());
                HandoffEnvelope {
                    item_id: parsed.item_id.trim().to_string(),
                    from_bot: config.handle.clone(),
                    target_bot: target,
                    note: parsed.note.trim().to_string(),
                    hops: next_hops,
                    chain,
                }
            };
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
        detail: err.to_string(),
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
    use super::*;
    use openremote_bots::{BotAutomationSpec, BotConfig};
    use tempfile::TempDir;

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
        assert_eq!(native_names.len(), 4);

        let look_around = tool_schemas(BriefConstraints::for_mode(
            BriefMode::LookAround,
            MemoryMode::Openremote,
        ));
        let la_names: Vec<&str> = look_around
            .iter()
            .filter_map(|v| v["name"].as_str())
            .collect();
        assert_eq!(la_names, vec!["bot_memory_search", "bot_schedule_list"]);

        let upkeep = tool_schemas(BriefConstraints::for_mode(
            BriefMode::MemoryUpkeep,
            MemoryMode::Openremote,
        ));
        assert!(upkeep.is_empty());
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
    fn dispatch_blocks_disallowed_tools_in_look_around_upkeep_and_native_memory() {
        let (_tmp, state) = setup_state();

        let la = BotMcpContext::with_mode("review-bot", BriefMode::LookAround);
        assert!(
            dispatch_tool(&state, &la, "bot_memory_search", json!({ "query": "main" })).is_ok()
        );
        assert!(dispatch_tool(&state, &la, "bot_schedule_list", json!({})).is_ok());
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
}
