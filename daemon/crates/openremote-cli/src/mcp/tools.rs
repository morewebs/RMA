//! Two-tier MCP tool catalog and execution dispatcher backed directly by
//! `rma-cli`'s in-process command engine and `DaemonClient`.
//!
//! Tier 1 (default `core` toolset) provides 12 concise, high-frequency typed
//! tools matching Cloud MCP ergonomics PLUS `rma_cli_help` and `rma_cli_exec`
//! (structured no-shell argv dispatch into `rma-cli`), keeping total prompt
//! schema overhead well under 2,200 tokens while exposing 100% of RMA.
//!
//! Tier 2 (`--toolsets bots,automations,plugins,browser,github,ops` or `all`)
//! optionally promotes additional domain tools directly into `tools/list`.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::client::{DaemonClient, SendMode, TurnWaitResult};
use crate::commands::{
    AccessKind, Command, CommandMeta, Domain, ExecContext, execute_command, parse_cli_args,
    render_command_help,
};
use crate::config::EnvLookup;
use crate::events::{assistant_text, newest_turn};
use crate::format::{OutputFormat, extract_primary_id};
use crate::resolve::{resolve_chat_id, resolve_device_id, resolve_project_id};

use super::compact;
use super::policy::{McpPolicy, Toolset};
use super::reach::extra_permissions;

/// The longest a chat or prompt tool waits for a reply, kept under the
/// one-minute tool limit some Apps hold calls to: a call they give up on is
/// one they may make again. A longer turn is waited for with another call.
const MAX_WAIT_SECONDS: u64 = 45;

/// How long after a tool call began a wait for workers in it keeps its
/// request open, whatever the call did before (`team spawn --wait` starts the
/// worker first). The daemon answers 15 seconds before that, so within
/// `MAX_WAIT_SECONDS` of the call: an answer that comes after the App gave up
/// takes a worker's report with it.
const TEAM_WAIT_HOLD: Duration = Duration::from_secs(MAX_WAIT_SECONDS + 15);

/// Build the MCP `tools/list` array respecting active toolsets and policy.
pub fn visible_tools(policy: &McpPolicy) -> Vec<Value> {
    let mut tools = Vec::new();
    let can_write = !policy.read_only;

    if policy.toolsets.contains(&Toolset::Core) {
        if policy.allows_domain(Domain::System) && policy.has_scope("machines:read") {
            tools.push(tool(
                "rma_status",
                "Inspect local RMA daemon health, version, mode, browser hosting, and counts of Apps, chats, and Cloud devices.",
                true,
                json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            ));
        }

        if policy.allows_domain(Domain::Devices) && policy.has_scope("machines:read") {
            tools.push(tool(
                "rma_list_devices",
                "List this computer, linked OpenRemote Cloud devices (with online status and IDs), and local/SSH machines.",
                true,
                json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            ));
            tools.push(tool(
                "rma_get_machine_info",
                "Inspect available agent harnesses/Apps, daemon version, and registered project folders on this computer or a linked Cloud device.",
                true,
                json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Optional Cloud device name, UUID, prefix, or 'local'." }
                    },
                    "additionalProperties": false
                }),
            ));
        }

        if policy.allows_domain(Domain::Chats) && policy.has_scope("chats:read") {
            tools.push(tool(
                "rma_list_chats",
                "List local and synced RMA chats, optionally filtered by device, status, or harness. 'total' counts every match.",
                true,
                json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Optional Cloud device name, UUID, or 'local'." },
                        "status": { "type": "string", "description": "Optional status filter (working, waiting, idle, stopped, failed)." },
                        "harness": { "type": "string", "description": "Optional App/harness ID filter (e.g. claude, codex, opencode)." },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "description": "Default 50." },
                        "full": { "type": "boolean", "description": "Every field of each chat." }
                    },
                    "additionalProperties": false
                }),
            ));
            tools.push(tool(
                "rma_read_chat",
                "Read a chat's status, newest messages and steps (or raw events), and pending approvals/questions.",
                true,
                json!({
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string", "description": "Chat UUID, prefix (>=4 chars), or exact title." },
                        "from_seq": { "type": "integer", "minimum": 0, "description": "Read on from this event, like a previous next_seq or a message's seq. Default: the newest messages." },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Most messages and steps, or raw events (default 50)." },
                        "raw": { "type": "boolean", "description": "Return raw daemon events instead of condensed messages." }
                    },
                    "required": ["chat_id"],
                    "additionalProperties": false
                }),
            ));
        }

        if policy.allows_domain(Domain::Approvals)
            && (policy.has_scope("chats:read") || policy.has_scope("approvals:answer"))
        {
            tools.push(tool(
                "rma_list_pending_approvals",
                "List pending tool permission approvals and agent questions waiting for a response.",
                true,
                json!({
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string", "description": "Optional chat UUID, prefix, or title." }
                    },
                    "additionalProperties": false
                }),
            ));
        }

        if can_write && policy.allows_domain(Domain::Chats) && policy.has_scope("chats:create") {
            tools.push(tool(
                "rma_create_chat",
                "Create a new RMA chat on this machine or a linked Cloud device, optionally sending an initial prompt and waiting for its reply.",
                false,
                json!({
                    "type": "object",
                    "properties": {
                        "harness": { "type": "string", "description": "Agent App ID (e.g. claude, codex, grok, pi, opencode, agy, muse, or ACP id)." },
                        "workspace": { "type": "string", "description": "Optional absolute directory path." },
                        "title": { "type": "string" },
                        "prompt": { "type": "string", "description": "Optional initial message." },
                        "model": { "type": "string" },
                        "effort": { "type": "string" },
                        "permission_mode": { "type": "string" },
                        "bot_id": { "type": "string", "description": "Optional local RMA Bot ID to bind." },
                        "fast": { "type": "boolean" },
                        "synced": { "type": "boolean" },
                        "device": { "type": "string", "description": "Optional target Cloud device name or UUID." },
                        "wait_seconds": { "type": "integer", "minimum": 0, "maximum": 45 },
                        "include_events": { "type": "boolean", "description": "Add a waited turn's raw events to its reply." },
                        "request_id": { "type": "string", "description": "Retry key: the same key never makes a second chat." }
                    },
                    "required": ["harness"],
                    "additionalProperties": false
                }),
            ));
        }

        if can_write && policy.allows_domain(Domain::Chats) && policy.has_scope("chats:prompt") {
            tools.push(tool(
                "rma_send_prompt",
                "Send a prompt (or queue/steer) to an existing chat. Set wait_seconds to stream race-free until the turn settles or hits an approval.",
                false,
                json!({
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string", "description": "Chat UUID, prefix, or exact title." },
                        "text": { "type": "string" },
                        "mode": { "type": "string", "enum": ["prompt", "queue", "steer"] },
                        "dismiss_questions": { "type": "boolean" },
                        "wait_seconds": { "type": "integer", "minimum": 0, "maximum": 45 },
                        "include_events": { "type": "boolean", "description": "Add a waited turn's raw events to its reply." },
                        "request_id": { "type": "string", "description": "Retry key: the same key never sends twice." }
                    },
                    "required": ["chat_id", "text"],
                    "additionalProperties": false
                }),
            ));
        }

        if can_write && policy.allows_domain(Domain::Chats) && policy.has_scope("chats:control") {
            tools.push(tool(
                "rma_control_chat",
                "Control a chat: interrupt, stop, resume, wake, rename, update_settings, set_workspace, set_sync, delete, fork, revert, or team_stop.",
                false,
                json!({
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string" },
                        "action": {
                            "type": "string",
                            "enum": [
                                "interrupt", "stop", "resume", "wake", "rename",
                                "update_settings", "set_workspace", "set_sync",
                                "delete", "fork", "revert", "team_stop"
                            ]
                        },
                        "title": { "type": "string" },
                        "model": { "type": "string" },
                        "effort": { "type": "string" },
                        "permission_mode": { "type": "string" },
                        "fast": { "type": "boolean" },
                        "project": { "type": "string", "description": "Project ID or folder path for set_workspace." },
                        "synced": { "type": "boolean" },
                        "before_message_id": { "type": "string", "description": "Message ID for fork." },
                        "inclusive": { "type": "boolean" },
                        "turn_id": { "type": "string", "description": "Turn ID for revert." },
                        "revert_mode": { "type": "string", "enum": ["files_only", "files_and_rewind"] },
                        "force": { "type": "boolean" }
                    },
                    "required": ["chat_id", "action"],
                    "additionalProperties": false
                }),
            ));
        }

        if can_write
            && policy.allows_domain(Domain::Approvals)
            && policy.has_scope("approvals:answer")
        {
            tools.push(tool(
                "rma_answer_approval",
                "Answer a pending tool permission approval or agent question. Pass exactly one of choice, text, answers, or skip=true.",
                false,
                json!({
                    "type": "object",
                    "properties": {
                        "decision_id": { "type": "string" },
                        "choice": { "type": "string", "description": "One of the decision's own option ids (each App has its own words)." },
                        "text": { "type": "string" },
                        "answers": {
                            "type": "array",
                            "items": { "type": "array", "items": { "type": "string" } }
                        },
                        "skip": { "type": "boolean" }
                    },
                    "required": ["decision_id"],
                    "additionalProperties": false
                }),
            ));
        }

        // Full RMA CLI bridge (zero-shell in-process dispatch into `rma-cli`).
        tools.push(tool(
            "rma_cli_help",
            "Discover all rma-cli commands and flags (bots, automations, plugins, marketplaces, mcp-servers, skills, github, browser, acp, endpoints, projects, cloud, pair, push, api). Pass [] for top-level or e.g. ['bot'] / ['plugin', 'install'].",
            true,
            json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Subcommand path tokens, e.g. [] or ['bot', 'create']."
                    }
                },
                "additionalProperties": false
            }),
        ));
        tools.push(tool(
            "rma_cli_exec",
            "Run any rma-cli subcommand in-process with structured argv tokens (no shell) and return JSON. Use rma_cli_help first if unsure of flags. Subject to this server's read-only, scope, and domain policy.",
            false,
            json!({
                "type": "object",
                "properties": {
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "Exact CLI arguments without leading 'rma-cli', e.g. ['bot', 'list'] or ['github', 'prs', '--limit', '5']."
                    },
                    "device": { "type": "string", "description": "Optional Cloud device name, UUID, or 'local'." }
                },
                "required": ["args"],
                "additionalProperties": false
            }),
        ));
    }

    // ---- Tier 2 optional domain toolsets ----
    if policy.toolsets.contains(&Toolset::Bots) && policy.allows_domain(Domain::Bots) {
        tools.push(tool(
            "rma_bots_list",
            "List local RMA Bots and optional full configuration.",
            true,
            json!({
                "type": "object",
                "properties": { "full": { "type": "boolean" } },
                "additionalProperties": false
            }),
        ));
    }
    if policy.toolsets.contains(&Toolset::Automations) && policy.allows_domain(Domain::Automations)
    {
        tools.push(tool(
            "rma_automations_list",
            "List configured local RMA automation rules.",
            true,
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        ));
    }
    if policy.toolsets.contains(&Toolset::Plugins) && policy.allows_domain(Domain::Plugins) {
        tools.push(tool(
            "rma_plugins_list",
            "List installed RMA plugins and discovered skills.",
            true,
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        ));
    }
    if policy.toolsets.contains(&Toolset::Browser) && policy.allows_domain(Domain::Browser) {
        tools.push(tool(
            "rma_browser_state",
            "Inspect RMA built-in browser state, open tabs, and bookmarks.",
            true,
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        ));
    }
    if policy.toolsets.contains(&Toolset::Github) && policy.allows_domain(Domain::Github) {
        tools.push(tool(
            "rma_github_query",
            "List GitHub issues or pull requests via RMA's local gh adapter.",
            true,
            json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["issues", "prs"] },
                    "repo": { "type": "string" },
                    "cwd": { "type": "string" },
                    "state": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "bodies": { "type": "boolean", "description": "Include issue texts." }
                },
                "required": ["kind"],
                "additionalProperties": false
            }),
        ));
    }
    if policy.toolsets.contains(&Toolset::Ops) && policy.allows_domain(Domain::Projects) {
        tools.push(tool(
            "rma_projects_list",
            "List registered RMA project folders.",
            true,
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        ));
    }

    tools
}

fn tool(name: &str, description: &str, read_only: bool, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": {
            "readOnlyHint": read_only
        }
    })
}

pub fn ok_result(value: &Value, policy: &McpPolicy) -> Value {
    let text = compact::fitted(value, policy.max_output_bytes);
    json!({
        "content": [{ "type": "text", "text": text }]
    })
}

pub fn text_result(text: &str, policy: &McpPolicy) -> Value {
    let bounded = if text.len() <= policy.max_output_bytes {
        text.to_string()
    } else {
        let mut cut = policy
            .max_output_bytes
            .saturating_sub(64)
            .max(64)
            .min(text.len());
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        format!(
            "{}\n...[truncated {} bytes]",
            &text[..cut],
            text.len() - cut
        )
    };
    json!({
        "content": [{ "type": "text", "text": bounded }]
    })
}

pub fn err_result(message: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": message.into() }],
        "isError": true
    })
}

/// Dispatch `rma_cli_help` without needing a running daemon.
pub fn call_offline_tool(name: &str, args: &Value, policy: &McpPolicy) -> Option<Value> {
    if name != "rma_cli_help" {
        return None;
    }
    let path: Vec<String> = args
        .get("path")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Some(match render_command_help(&path) {
        Ok(help) => text_result(&help, policy),
        Err(err) => err_result(err),
    })
}

/// Dispatch any daemon-backed MCP tool call.
pub async fn call_tool(
    client: &DaemonClient,
    env: &EnvLookup,
    policy: &McpPolicy,
    name: &str,
    args: &Value,
) -> Value {
    if let Some(offline) = call_offline_tool(name, args, policy) {
        return offline;
    }
    match Box::pin(execute_tool_inner(client, env, policy, name, args)).await {
        Ok(val) => ok_result(&val, policy),
        Err(msg) => err_result(msg),
    }
}

async fn execute_tool_inner(
    client: &DaemonClient,
    env: &EnvLookup,
    policy: &McpPolicy,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "rma_status" => Box::pin(tool_status(client, policy)).await,
        "rma_list_devices" => Box::pin(tool_list_devices(client, policy)).await,
        "rma_get_machine_info" => Box::pin(tool_get_machine_info(client, policy, args)).await,
        "rma_list_chats" => Box::pin(tool_list_chats(client, policy, args)).await,
        "rma_read_chat" => Box::pin(tool_read_chat(client, env, policy, args)).await,
        "rma_create_chat" => Box::pin(tool_create_chat(client, policy, args)).await,
        "rma_send_prompt" => Box::pin(tool_send_prompt(client, policy, args)).await,
        "rma_control_chat" => Box::pin(tool_control_chat(client, policy, args)).await,
        "rma_list_pending_approvals" => {
            Box::pin(tool_list_pending_approvals(client, env, policy, args)).await
        }
        "rma_answer_approval" => Box::pin(tool_answer_approval(client, policy, args)).await,
        "rma_cli_exec" => Box::pin(tool_cli_exec(client, env, policy, args)).await,
        "rma_bots_list" => {
            policy.check_command(&CommandMeta::new(Domain::Bots, AccessKind::Read), None)?;
            let full = args.get("full").and_then(Value::as_bool).unwrap_or(false);
            Box::pin(client.list_bots(full))
                .await
                .map_err(|e| e.to_string())
        }
        "rma_automations_list" => {
            policy.check_command(
                &CommandMeta::new(Domain::Automations, AccessKind::Read),
                None,
            )?;
            Box::pin(client.list_automations())
                .await
                .map_err(|e| e.to_string())
        }
        "rma_plugins_list" => Box::pin(tool_plugins_list(client, policy)).await,
        "rma_browser_state" => {
            policy.check_command(&CommandMeta::new(Domain::Browser, AccessKind::Read), None)?;
            Box::pin(client.browser_state())
                .await
                .map_err(|e| e.to_string())
        }
        "rma_github_query" => Box::pin(tool_github_query(client, policy, args)).await,
        "rma_projects_list" => {
            policy.check_command(&CommandMeta::new(Domain::Projects, AccessKind::Read), None)?;
            Box::pin(client.list_projects())
                .await
                .map_err(|e| e.to_string())
        }
        other => Err(format!("unknown tool '{other}'")),
    }
}

async fn tool_status(client: &DaemonClient, policy: &McpPolicy) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::System, AccessKind::Read), None)?;
    let (daemon, caps, chats, devices) = tokio::join!(
        Box::pin(client.daemon_status()),
        Box::pin(client.capabilities()),
        Box::pin(client.list_chats()),
        Box::pin(client.list_cloud_devices()),
    );
    let caps = caps.map_err(|e| e.to_string())?;
    let cfg = client.config_snapshot().await;
    Ok(json!({
        "url": cfg.base_url,
        "daemon": daemon.ok(),
        "version": caps.get("daemon"),
        "harnesses": caps.get("harnesses"),
        "chat_count": chats.ok().and_then(|v| v.as_array().map(Vec::len)).unwrap_or(0),
        "cloud_device_count": devices
            .ok()
            .and_then(|v| v.get("devices").and_then(Value::as_array).map(Vec::len))
            .unwrap_or(0),
    }))
}

async fn tool_list_devices(client: &DaemonClient, policy: &McpPolicy) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Devices, AccessKind::Read), None)?;
    let (cloud, machines, daemon) = tokio::join!(
        Box::pin(client.list_cloud_devices()),
        Box::pin(client.list_machines()),
        Box::pin(client.daemon_status()),
    );
    Ok(json!({
        "local": daemon.ok(),
        "cloud_devices": cloud.ok().and_then(|v| v.get("devices").cloned()).unwrap_or_else(|| json!([])),
        "machines": machines.unwrap_or_else(|_| json!([])),
    }))
}

async fn tool_get_machine_info(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Devices, AccessKind::Read), None)?;
    let scoped = scoped_client(client, policy, opt_str(args, "device")).await?;
    let (caps, projects) = tokio::join!(
        Box::pin(scoped.capabilities()),
        Box::pin(scoped.list_projects()),
    );
    let caps = caps.map_err(|e| e.to_string())?;
    Ok(json!({
        "device": scoped.device_id().unwrap_or("local"),
        "daemon_version": caps.get("daemon"),
        "harnesses": caps.get("harnesses").cloned().unwrap_or_else(|| json!([])),
        "projects": projects.unwrap_or_else(|_| json!([])),
    }))
}

async fn tool_list_chats(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Chats, AccessKind::Read), None)?;
    let scoped = scoped_client(client, policy, opt_str(args, "device")).await?;
    let val = scoped.list_chats().await.map_err(|e| e.to_string())?;
    let mut rows = val.as_array().cloned().unwrap_or_default();
    if let Some(st) = opt_str(args, "status") {
        rows.retain(|r| {
            r.get("status")
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case(st))
        });
    }
    if let Some(h) = opt_str(args, "harness") {
        rows.retain(|r| {
            r.get("harness")
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case(h))
        });
    }
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    let total = rows.len();
    rows.truncate(limit);
    if !flag(args, "full") {
        rows = rows.iter().map(compact::chat_row).collect();
    }
    Ok(json!({ "chats": rows, "count": rows.len(), "total": total }))
}

async fn tool_read_chat(
    client: &DaemonClient,
    env: &EnvLookup,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Chats, AccessKind::Read), None)?;
    let sel = req_str(args, "chat_id")?;
    let id = resolve_chat_id(client, sel)
        .await
        .map_err(|e| e.to_string())?;
    let from_seq = args.get("from_seq").and_then(Value::as_u64);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, 500))
        .or(Some(50));
    let raw = args.get("raw").and_then(Value::as_bool).unwrap_or(false);
    let mut argv = vec!["chat".into(), "read".into(), id];
    if let Some(f) = from_seq {
        argv.push("--from-seq".into());
        argv.push(f.to_string());
    }
    if let Some(l) = limit {
        argv.push("--limit".into());
        argv.push(l.to_string());
    }
    if raw {
        argv.push("--raw".into());
    }
    let mut read = Box::pin(run_in_process_cli(client, env, policy, &argv, None)).await?;
    let key = if raw { "events" } else { "messages" };
    if !raw {
        read["session"] = compact::chat_head(&read["session"]);
    }
    compact::fit_history(&mut read, key, from_seq.is_some(), policy.max_output_bytes);
    Ok(read)
}

async fn tool_create_chat(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    let meta = CommandMeta::new(Domain::Chats, AccessKind::Write).needing("chats:create");
    policy.check_command(&meta, None)?;
    if opt_str(args, "prompt").is_some() {
        policy.needs("chats:prompt")?;
    }
    if opt_str(args, "permission_mode").is_some() {
        policy.needs("chats:permissions")?;
    }
    let scoped = scoped_client(client, policy, opt_str(args, "device")).await?;
    let harness = req_str(args, "harness")?;
    let mut body = json!({
        "harness": harness,
        "fast": args.get("fast").and_then(Value::as_bool).unwrap_or(false),
        "synced": args.get("synced").and_then(Value::as_bool).unwrap_or(false),
    });
    for (k, target) in [
        ("workspace", "workspace"),
        ("model", "model"),
        ("effort", "effort"),
        ("permission_mode", "permission_mode"),
        ("bot_id", "bot_id"),
    ] {
        if let Some(v) = opt_str(args, k) {
            body[target] = Value::String(v.to_string());
        }
    }
    // The caller's key makes a retry the same request to the daemon, which
    // answers it from the first one's receipt; the prompt gets a key of its
    // own derived from it.
    let key = retry_key(args)?;
    if let Some(key) = key {
        body["request_id"] = Value::String(key.to_string());
    }
    let prompt_key = key.map(|k| format!("{k}:prompt"));
    let created = scoped.create_chat(body).await.map_err(|e| e.to_string())?;
    let id = extract_primary_id(&created)
        .ok_or_else(|| "daemon response missing chat id".to_string())?;
    if let Some(title) = opt_str(args, "title") {
        let _ = scoped.rename_chat(&id, title, None).await;
    }
    if let Some(prompt) = opt_str(args, "prompt") {
        let wait = args
            .get("wait_seconds")
            .and_then(Value::as_u64)
            .map(|s| s.min(MAX_WAIT_SECONDS))
            .unwrap_or(0);
        if wait > 0 {
            let (sent, turn) = Box::pin(send_and_wait(
                &scoped,
                &id,
                prompt,
                SendMode::Prompt,
                false,
                prompt_key.as_deref(),
                wait,
            ))
            .await?;
            return Ok(json!({
                "session": created,
                "prompt": sent,
                "wait": compact::wait(&turn, flag(args, "include_events")),
            }));
        }
        let sent = scoped
            .send_message(
                &id,
                prompt,
                SendMode::Prompt,
                &[],
                false,
                prompt_key.as_deref(),
            )
            .await
            .map_err(|e| e.to_string())?;
        return Ok(json!({ "session": created, "prompt": sent }));
    }
    Ok(json!({ "session": created }))
}

async fn tool_send_prompt(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    let sel = req_str(args, "chat_id")?;
    let text = req_str(args, "text")?;
    let id = resolve_chat_id(client, sel)
        .await
        .map_err(|e| e.to_string())?;
    policy.check_command(
        &CommandMeta::new(Domain::Chats, AccessKind::Write).with_chat(Some(id.clone())),
        Some(&id),
    )?;
    let mode = match opt_str(args, "mode").unwrap_or("prompt") {
        "prompt" => SendMode::Prompt,
        "queue" => SendMode::Queue,
        "steer" => SendMode::Steer,
        other => {
            return Err(format!(
                "invalid mode '{other}' (use prompt, queue, or steer)"
            ));
        }
    };
    let dismiss = args
        .get("dismiss_questions")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let wait = args
        .get("wait_seconds")
        .and_then(Value::as_u64)
        .map(|s| s.min(MAX_WAIT_SECONDS))
        .unwrap_or(0);
    let key = retry_key(args)?;
    if wait > 0 {
        let (sent, turn) =
            Box::pin(send_and_wait(client, &id, text, mode, dismiss, key, wait)).await?;
        let turn = compact::wait(&turn, flag(args, "include_events"));
        Ok(json!({ "sent": sent, "wait": turn }))
    } else {
        let sent = client
            .send_message(&id, text, mode, &[], dismiss, key)
            .await
            .map_err(|e| e.to_string())?;
        Ok(json!({ "sent": sent, "chat_id": id }))
    }
}

/// The caller's retry key, short enough that the key derived from it for a
/// new chat's prompt is one the daemon accepts too.
fn retry_key(args: &Value) -> Result<Option<&str>, String> {
    match opt_str(args, "request_id") {
        Some(key) if key.len() > 120 => Err("request_id is at most 120 characters".into()),
        key => Ok(key),
    }
}

/// Send a prompt and wait up to `wait` seconds for its turn. A prompt the
/// daemon already took under `key` (an App's retry of a call it gave up
/// on) starts no turn of its own when sent again, so the turn the first
/// call started is waited for, or read once it has ended, instead of
/// waiting out the whole wait for a turn that never comes.
async fn send_and_wait(
    client: &DaemonClient,
    id: &str,
    text: &str,
    mode: SendMode,
    dismiss: bool,
    key: Option<&str>,
    wait: u64,
) -> Result<(Value, TurnWaitResult), String> {
    let taken = match key {
        Some(key) => client.get_receipt(key).await.ok().is_some_and(|receipt| {
            receipt.get("status").and_then(Value::as_str) != Some("unknown")
        }),
        None => false,
    };
    if taken {
        let sent = client
            .send_message(id, text, mode, &[], dismiss, key)
            .await
            .map_err(|e| e.to_string())?;
        let mut turn = client
            .wait_for_turn(id, None, wait)
            .await
            .map_err(|e| e.to_string())?;
        // A turn that had ended before this wait began was not streamed: its
        // words are read from the chat.
        if turn.settled && turn.reply.is_empty() && turn.events.is_empty() {
            if let Ok(chat) = client.read_chat_transcript(id, None, Some(50)).await {
                let events = chat.get("events").and_then(Value::as_array);
                turn.reply = assistant_text(newest_turn(events.map_or(&[], Vec::as_slice)));
            }
        }
        return Ok((sent, turn));
    }
    Box::pin(client.send_and_wait(id, text, mode, &[], dismiss, key, wait))
        .await
        .map_err(|e| e.to_string())
}

async fn tool_control_chat(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    let sel = req_str(args, "chat_id")?;
    let action = req_str(args, "action")?;
    let id = resolve_chat_id(client, sel)
        .await
        .map_err(|e| e.to_string())?;
    policy.check_command(
        &CommandMeta::new(Domain::Chats, AccessKind::Control).with_chat(Some(id.clone())),
        Some(&id),
    )?;
    match action {
        "interrupt" => client
            .interrupt_chat(&id, None)
            .await
            .map_err(|e| e.to_string()),
        "stop" => client
            .stop_chat_with_id(&id, None)
            .await
            .map_err(|e| e.to_string()),
        "resume" => client
            .resume_chat(&id, None)
            .await
            .map_err(|e| e.to_string()),
        "wake" => client.wake_chat(&id).await.map_err(|e| e.to_string()),
        "rename" => {
            let title = req_str(args, "title")?;
            client
                .rename_chat(&id, title, None)
                .await
                .map_err(|e| e.to_string())
        }
        "update_settings" => {
            if opt_str(args, "permission_mode").is_some() {
                policy.needs("chats:permissions")?;
            }
            let mut patch = serde_json::Map::new();
            for k in ["model", "effort", "permission_mode"] {
                if let Some(v) = opt_str(args, k) {
                    patch.insert(k.into(), Value::String(v.to_string()));
                }
            }
            if let Some(fast) = args.get("fast").and_then(Value::as_bool) {
                patch.insert("fast".into(), Value::Bool(fast));
            }
            if patch.is_empty() {
                return Err(
                    "update_settings requires at least one of model, effort, permission_mode, or fast"
                        .into(),
                );
            }
            client
                .set_chat_settings(&id, Value::Object(patch), None)
                .await
                .map_err(|e| e.to_string())
        }
        "set_workspace" => {
            let proj = match opt_str(args, "project") {
                Some(p) => Some(
                    resolve_project_id(client, p)
                        .await
                        .map_err(|e| e.to_string())?,
                ),
                None => None,
            };
            client
                .set_chat_workspace(&id, proj.as_deref(), None)
                .await
                .map_err(|e| e.to_string())
        }
        "set_sync" => {
            let synced = args.get("synced").and_then(Value::as_bool).unwrap_or(true);
            client
                .set_chat_sync(&id, synced, None)
                .await
                .map_err(|e| e.to_string())
        }
        "delete" => client.delete_chat(&id).await.map_err(|e| e.to_string()),
        "fork" => {
            let before = req_str(args, "before_message_id")?;
            let inclusive = args
                .get("inclusive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            client
                .fork_chat_with_id(&id, before, !inclusive, None)
                .await
                .map_err(|e| e.to_string())
        }
        "revert" => {
            let turn_id = req_str(args, "turn_id")?;
            let mode = opt_str(args, "revert_mode").unwrap_or("files_only");
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            client
                .revert_turn_with_id(&id, turn_id, mode, force, None)
                .await
                .map_err(|e| e.to_string())
        }
        "team_stop" => client.stop_chat_team(&id).await.map_err(|e| e.to_string()),
        other => Err(format!("unknown control action '{other}'")),
    }
}

async fn tool_list_pending_approvals(
    client: &DaemonClient,
    env: &EnvLookup,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Approvals, AccessKind::Read), None)?;
    let mut argv = vec!["approval".into(), "list".into()];
    if let Some(cid) = opt_str(args, "chat_id") {
        argv.push("--chat".into());
        argv.push(cid.to_string());
    }
    Box::pin(run_in_process_cli(client, env, policy, &argv, None)).await
}

async fn tool_answer_approval(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    let decision_id = req_str(args, "decision_id")?;
    // Resolve the owning chat when self-approval guard is active.
    let owner_chat = if policy.caller_chat_id.is_some() && !policy.allow_self_control {
        find_decision_session(client, decision_id).await
    } else {
        None
    };
    policy.check_approval_target(owner_chat.as_deref())?;

    let choice = opt_str(args, "choice");
    let text = opt_str(args, "text");
    let answers = args.get("answers").and_then(Value::as_array);
    let skip = args.get("skip").and_then(Value::as_bool).unwrap_or(false);
    let count = usize::from(choice.is_some())
        + usize::from(text.is_some())
        + usize::from(answers.is_some())
        + usize::from(skip);
    if count != 1 {
        return Err("provide exactly one of choice, text, answers, or skip=true".into());
    }
    let reply = if skip {
        Some(json!({ "kind": "skip" }))
    } else if let Some(t) = text {
        Some(json!({ "kind": "text", "text": t }))
    } else {
        answers.map(|arr| json!({ "kind": "answers", "answers": arr }))
    };
    client
        .answer_decision(decision_id, choice, reply, None)
        .await
        .map_err(|e| e.to_string())
}

async fn tool_cli_exec(
    client: &DaemonClient,
    env: &EnvLookup,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    let raw_args = args
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing required array argument 'args'".to_string())?;
    let argv: Vec<String> = raw_args
        .iter()
        .map(|v| {
            v.as_str()
                .map(String::from)
                .ok_or_else(|| "every element in 'args' must be a string".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    if argv.is_empty() {
        return Err("'args' must contain at least one CLI token".into());
    }
    Box::pin(run_in_process_cli(
        client,
        env,
        policy,
        &argv,
        opt_str(args, "device"),
    ))
    .await
}

async fn tool_plugins_list(client: &DaemonClient, policy: &McpPolicy) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Plugins, AccessKind::Read), None)?;
    let (plugins, skills) = tokio::join!(
        Box::pin(client.list_plugins()),
        Box::pin(client.list_skills(None, None)),
    );
    Ok(json!({
        "plugins": plugins.unwrap_or_else(|_| json!([])),
        "skills": skills.unwrap_or_else(|_| json!({ "skills": [] })),
    }))
}

async fn tool_github_query(
    client: &DaemonClient,
    policy: &McpPolicy,
    args: &Value,
) -> Result<Value, String> {
    policy.check_command(&CommandMeta::new(Domain::Github, AccessKind::Read), None)?;
    let kind = req_str(args, "kind")?;
    let limit = args.get("limit").and_then(Value::as_u64).map(|n| n as u32);
    match kind {
        "issues" => client
            .github_issues(
                opt_str(args, "repo"),
                opt_str(args, "cwd"),
                opt_str(args, "state"),
                None,
                limit,
            )
            .await
            .map(|mut issues| {
                if !flag(args, "bodies") {
                    compact::without_bodies(&mut issues);
                }
                issues
            })
            .map_err(|e| e.to_string()),
        "prs" => client
            .github_prs(
                opt_str(args, "repo"),
                opt_str(args, "cwd"),
                opt_str(args, "state"),
                limit,
            )
            .await
            .map_err(|e| e.to_string()),
        other => Err(format!("unknown github query kind '{other}'")),
    }
}

/// Parse and run an `rma-cli` command in-process, enforcing [`McpPolicy`]
/// before any network call is made.
async fn run_in_process_cli(
    client: &DaemonClient,
    env: &EnvLookup,
    policy: &McpPolicy,
    argv: &[String],
    device_override: Option<&str>,
) -> Result<Value, String> {
    let started = Instant::now();
    let mut parsed = match parse_cli_args("rma-cli", argv) {
        Ok(cli) => cli,
        Err(err) => {
            use clap::error::ErrorKind;
            if matches!(
                err.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) {
                return Ok(json!({ "text": err.to_string() }));
            }
            return Err(err.to_string());
        }
    };

    // Never allow recursive `rma-cli mcp` or interactive unbounded `chat tail` without `--limit`.
    if matches!(parsed.command, Command::Mcp(_)) {
        return Err("cannot invoke `rma-cli mcp` recursively inside rma-mcp".into());
    }
    if let Command::Chat {
        cmd: crate::commands::chat::ChatCommand::Tail { limit: None, .. },
    } = &parsed.command
    {
        return Err(
            "`chat tail` inside rma-mcp requires `--limit <n>` (or use `chat read` / `chat wait`)"
                .into(),
        );
    }

    let extra = extra_permissions(&mut parsed.command)?;
    let meta = parsed.command.meta();

    // Self-approval guard for `approval answer` or raw `api POST /decisions/.../answer`.
    if meta.access == AccessKind::Approval {
        let decision_id = match &parsed.command {
            Command::Approval {
                cmd: crate::commands::chat::ApprovalCommand::Answer { decision_id, .. },
            } => Some(decision_id.as_str()),
            _ => None,
        };
        let owner = if policy.caller_chat_id.is_some() && !policy.allow_self_control {
            match decision_id {
                Some(did) => find_decision_session(client, did).await,
                None => None,
            }
        } else {
            None
        };
        policy.check_approval_target(owner.as_deref())?;
    }

    // Resolve target chat ID if self-recursion guard is active on mutating chat calls.
    let resolved_chat = if !policy.allow_self_control
        && policy.caller_chat_id.is_some()
        && meta.access.is_mutating()
    {
        if let Some(ref sel) = meta.target_chat {
            resolve_chat_id(client, sel).await.ok()
        } else {
            None
        }
    } else {
        None
    };

    policy.check_command(&meta, resolved_chat.as_deref())?;
    for permission in extra {
        policy.needs(permission)?;
    }

    let dev_sel = device_override.or(parsed.globals.device.as_deref());
    let scoped = scoped_client(client, policy, dev_sel)
        .await?
        .holding_team_waits_until(started + TEAM_WAIT_HOLD);

    let ctx = ExecContext {
        client: scoped,
        env: env.clone(),
        is_tty: false,
        request_id: parsed.globals.request_id,
        output_format: OutputFormat::Json,
    };

    let mut sink = Vec::<u8>::new();
    match Box::pin(execute_command(parsed.command, &ctx, &mut sink)).await {
        Ok(Some(mut out)) => {
            compact::without_echo(&mut out.data);
            Ok(out.data)
        }
        Ok(None) => {
            // Streaming command (`chat tail --limit N`) wrote NDJSON lines to `sink`.
            let text = String::from_utf8_lossy(&sink);
            let lines: Vec<Value> = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| {
                    serde_json::from_str::<Value>(l).unwrap_or_else(|_| Value::String(l.into()))
                })
                .collect();
            Ok(json!({ "events": lines }))
        }
        Err(err) => Err(err.to_string()),
    }
}

async fn scoped_client(
    client: &DaemonClient,
    policy: &McpPolicy,
    device_selector: Option<&str>,
) -> Result<DaemonClient, String> {
    let resolved = match device_selector.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sel) => resolve_device_id(client, sel)
            .await
            .map_err(|e| e.to_string())?,
        None => None,
    };
    policy.check_device(resolved.as_deref())?;
    Ok(client.for_device(resolved))
}

async fn find_decision_session(client: &DaemonClient, decision_id: &str) -> Option<String> {
    let sessions = client.list_chats().await.ok()?;
    for row in sessions.as_array()? {
        let Some(cid) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        if let Ok(decs) = client.list_decisions(cid).await {
            if decs
                .as_array()
                .into_iter()
                .flatten()
                .any(|d| d.get("id").and_then(Value::as_str) == Some(decision_id))
            {
                return Some(cid.to_string());
            }
        }
    }
    None
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    opt_str(args, key).ok_or_else(|| format!("missing required string argument '{key}'"))
}

fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guardrail matching `openremote-daemon`'s `what_a_chat_pays_per_request`:
    /// default `rma-mcp` exposes 100% of RMA via Tier 1 + `rma_cli_exec`, while
    /// keeping the total prompt schema budget strictly under 2,200 tokens.
    #[test]
    fn default_core_tool_catalog_stays_within_prompt_token_budget() {
        let tools = visible_tools(&McpPolicy::default());
        assert_eq!(tools.len(), 12, "expected 12 core tools");
        let serialized = serde_json::to_string(&json!({ "tools": tools })).unwrap();
        let approx_tokens = serialized.len() / 4;
        assert!(
            approx_tokens <= 2_200,
            "core MCP tool catalog grew to ~{approx_tokens} tokens (budget 2,200)"
        );
    }

    #[test]
    fn read_only_policy_hides_mutating_core_tools() {
        let policy = McpPolicy {
            read_only: true,
            ..Default::default()
        };
        let names: Vec<String> = visible_tools(&policy)
            .into_iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str).map(String::from))
            .collect();
        assert!(names.contains(&"rma_status".into()));
        assert!(names.contains(&"rma_list_chats".into()));
        assert!(names.contains(&"rma_read_chat".into()));
        assert!(names.contains(&"rma_cli_help".into()));
        assert!(!names.contains(&"rma_create_chat".into()));
        assert!(!names.contains(&"rma_send_prompt".into()));
        assert!(!names.contains(&"rma_control_chat".into()));
        assert!(!names.contains(&"rma_answer_approval".into()));
    }

    #[test]
    fn mcp_tool_dispatch_futures_stay_small() {
        let env = EnvLookup::from_pairs([]);
        let cfg = crate::config::CliConfig::resolve(
            Some("http://127.0.0.1:1"),
            Some("tok"),
            None,
            &env,
            true,
        )
        .unwrap();
        let client = DaemonClient::new(cfg);
        let policy = McpPolicy::default();
        let args = json!({});
        let inner = execute_tool_inner(&client, &env, &policy, "rma_status", &args);
        assert!(
            std::mem::size_of_val(&inner) < 16_384,
            "execute_tool_inner future too large: {} bytes",
            std::mem::size_of_val(&inner)
        );
        drop(inner);
        let outer = call_tool(&client, &env, &policy, "rma_status", &args);
        assert!(
            std::mem::size_of_val(&outer) < 16_384,
            "call_tool future too large: {} bytes",
            std::mem::size_of_val(&outer)
        );
    }
}
