//! Local stdio Model Context Protocol (MCP) server (`rma-mcp`), built directly
//! on `rma-cli`'s command engine and `DaemonClient`.
//!
//! Stdout carries strictly newline-delimited JSON-RPC 2.0 frames — never logs,
//! warnings, or daemon startup banners. Any diagnostic output goes to stderr.

pub mod compact;
pub mod policy;
pub mod reach;
pub mod tools;

use std::collections::HashSet;
use std::path::PathBuf;

use clap::{Args, Parser};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::client::{ClientError, DaemonClient};
use crate::commands::Domain;
use crate::config::{CliConfig, EnvLookup, ResolveOptions};

use policy::{
    DEFAULT_MAX_OUTPUT_BYTES, MAX_MAX_OUTPUT_BYTES, MIN_MAX_OUTPUT_BYTES, McpPolicy, Toolset,
};

const SUPPORTED_PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const DEFAULT_PROTOCOL: &str = "2025-06-18";
const SERVER_NAME: &str = "rma-mcp";
const SERVER_TITLE: &str = "RMA Local MCP";
const SERVER_INSTRUCTIONS: &str = "Connected to local RMA via rma-cli. Use rma_status or rma_list_devices to orient, core rma_* tools for chats and approvals, and rma_cli_help + rma_cli_exec to access any other RMA domain (bots, automations, plugins, skills, github, browser, acp, endpoints, projects, cloud, pair, push, api).";

/// Standalone CLI arguments for the `rma-mcp` binary.
#[derive(Parser, Debug, Clone)]
#[command(
    name = "rma-mcp",
    version = env!("CARGO_PKG_VERSION"),
    about = "Local stdio MCP server for RMA, powered by rma-cli"
)]
pub struct StandaloneMcpCli {
    #[command(flatten)]
    pub args: McpArgs,
}

/// Configuration flags shared by `rma-mcp` and `rma-cli mcp`.
#[derive(Args, Debug, Clone, Default)]
pub struct McpArgs {
    /// Daemon base URL (overrides RMA_API_URL / OPENREMOTE_API_URL).
    #[arg(long)]
    pub url: Option<String>,

    /// Bearer token (overrides RMA_TOKEN / OPENREMOTE_TOKEN).
    #[arg(long)]
    pub token: Option<String>,

    /// Daemon data folder (overrides RMA_DATA_DIR / OPENREMOTE_DATA_DIR).
    #[arg(long)]
    pub data_dir: Option<PathBuf>,

    /// Do not auto-start `openremote-daemon serve` if no daemon is running.
    #[arg(long)]
    pub no_autostart: bool,

    /// Restrict this MCP server to read-only operations.
    #[arg(long)]
    pub read_only: bool,

    /// Comma-separated scope allowlist (e.g. machines:read,chats:read,chats:prompt,chats:create,chats:control,chats:permissions,approvals:answer,cli:read,cli:write,cli:control,all).
    #[arg(long)]
    pub scopes: Option<String>,

    /// Comma-separated domain allowlist (e.g. chats,approvals,devices,bots,github).
    #[arg(long)]
    pub allow_domains: Option<String>,

    /// Comma-separated domain denylist (e.g. api,plugins,pairing).
    #[arg(long)]
    pub deny_domains: Option<String>,

    /// Comma-separated device allowlist (UUIDs or 'local').
    #[arg(long)]
    pub allow_devices: Option<String>,

    /// Comma-separated toolsets promoted to top-level tools (core,bots,automations,plugins,browser,github,ops,all).
    #[arg(long, default_value = "core")]
    pub toolsets: String,

    /// Maximum response payload bytes returned per tool call (4096..=2097152).
    #[arg(long, default_value_t = DEFAULT_MAX_OUTPUT_BYTES)]
    pub max_output_bytes: usize,

    /// Allow an RMA-managed chat to control or approve its own session via rma-mcp (off by default).
    #[arg(long)]
    pub allow_self_control: bool,
}

impl McpArgs {
    pub fn build_policy(&self, env: &EnvLookup) -> Result<McpPolicy, String> {
        let toolsets = if self.toolsets.trim().is_empty() {
            Toolset::parse_list("core")?
        } else {
            Toolset::parse_list(&self.toolsets)?
        };

        let scopes = self.scopes.as_deref().map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect::<HashSet<_>>()
        });

        let allow_domains = match self.allow_domains.as_deref() {
            Some(raw) => Some(parse_domains(raw)?),
            None => None,
        };

        let deny_domains = match self.deny_domains.as_deref() {
            Some(raw) => parse_domains(raw)?,
            None => HashSet::new(),
        };

        let allow_devices = self.allow_devices.as_deref().map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<HashSet<_>>()
        });

        Ok(McpPolicy {
            read_only: self.read_only,
            scopes,
            withheld: HashSet::new(),
            allow_domains,
            deny_domains,
            allow_devices,
            caller_chat_id: None,
            allow_self_control: self.allow_self_control,
            max_output_bytes: self
                .max_output_bytes
                .clamp(MIN_MAX_OUTPUT_BYTES, MAX_MAX_OUTPUT_BYTES),
            toolsets,
        }
        .with_env_caller(env))
    }
}

fn parse_domains(raw: &str) -> Result<HashSet<Domain>, String> {
    let mut out = HashSet::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let domain = Domain::parse_name(item)
            .ok_or_else(|| format!("unknown domain '{item}' in rma-mcp policy"))?;
        out.insert(domain);
    }
    Ok(out)
}

/// Run the local stdio MCP server using process stdin/stdout.
pub async fn run_stdio_server(args: McpArgs, env: &EnvLookup) -> u8 {
    let policy = match args.build_policy(env) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("rma-mcp: {err}");
            return 2;
        }
    };
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    match serve_streams(stdin, stdout, args, policy, env).await {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("rma-mcp: {err}");
            1
        }
    }
}

/// What one connection has learned so far.
#[derive(Default)]
struct Session {
    client: Option<DaemonClient>,
    /// What the app that started `rma-mcp` calls itself.
    app: String,
}

/// Stateful JSON-RPC session loop over arbitrary async streams (enabling full
/// protocol integration tests without touching process stdio).
pub async fn serve_streams<R, W>(
    reader: R,
    mut writer: W,
    args: McpArgs,
    policy: McpPolicy,
    env: &EnvLookup,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = reader.lines();
    let mut session = Session::default();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let payload: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                write_frame(
                    &mut writer,
                    &jsonrpc_error(Value::Null, -32700, "Parse error"),
                )
                .await?;
                continue;
            }
        };

        match payload {
            Value::Object(obj) => {
                if let Some(reply) = Box::pin(handle_message(
                    Value::Object(obj),
                    &args,
                    &policy,
                    env,
                    &mut session,
                ))
                .await
                {
                    write_frame(&mut writer, &reply).await?;
                }
            }
            Value::Array(items) => {
                if items.is_empty() {
                    write_frame(
                        &mut writer,
                        &jsonrpc_error(Value::Null, -32600, "Invalid Request"),
                    )
                    .await?;
                    continue;
                }
                let mut replies = Vec::new();
                for item in items {
                    if let Some(reply) =
                        Box::pin(handle_message(item, &args, &policy, env, &mut session)).await
                    {
                        replies.push(reply);
                    }
                }
                if !replies.is_empty() {
                    write_frame(&mut writer, &Value::Array(replies)).await?;
                }
            }
            _ => {
                write_frame(
                    &mut writer,
                    &jsonrpc_error(Value::Null, -32600, "Invalid Request"),
                )
                .await?;
            }
        }
    }

    Ok(())
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &Value) -> std::io::Result<()> {
    let mut encoded = serde_json::to_string(frame).unwrap_or_else(|_| "{}".to_string());
    encoded.push('\n');
    writer.write_all(encoded.as_bytes()).await?;
    writer.flush().await
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

async fn ensure_client<'a>(
    slot: &'a mut Option<DaemonClient>,
    args: &McpArgs,
    env: &EnvLookup,
) -> Result<&'a DaemonClient, String> {
    if slot.is_none() {
        let opts = ResolveOptions {
            url: args.url.as_deref(),
            token: args.token.as_deref(),
            data_dir: args.data_dir.as_deref(),
            require_token: true,
            autostart: !args.no_autostart,
        };
        let (cfg, _) = CliConfig::resolve_or_autostart(opts, env)
            .await
            .map_err(|e| e.to_string())?;
        *slot = Some(DaemonClient::new(cfg));
    }
    Ok(slot.as_ref().expect("client initialized"))
}

/// What the app calls itself, in the words it shows people where it has them.
fn app_name(initialize: &Value) -> String {
    ["title", "name"]
        .iter()
        .filter_map(|key| initialize["clientInfo"][key].as_str())
        .map(str::trim)
        .find(|name| !name.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// The daemon, and what the user lets this app do there now. Asked before
/// every call, so a change holds from the next one.
async fn allowed<'a>(
    session: &'a mut Session,
    args: &McpArgs,
    policy: &McpPolicy,
    env: &EnvLookup,
) -> Result<(&'a DaemonClient, McpPolicy), String> {
    let client = ensure_client(&mut session.client, args, env).await?;
    let said = client
        .ask_as_mcp_app(&session.app, &policy.asked())
        .await
        .map_err(|err| match err {
            // Without this route nobody was asked, so nothing is allowed.
            ClientError::HttpStatus {
                status: 404 | 405, ..
            } => "the RMA on this computer is too old to ask the user about this app. Update RMA, then try again".to_string(),
            err => err.to_string(),
        })?;
    let name = said["name"].as_str().unwrap_or("this app");
    match said["state"].as_str() {
        Some("allowed") => {
            let granted: Vec<&str> = said["granted"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            Ok((client, policy.granted(&granted)))
        }
        Some("refused") => Err(format!(
            "the user does not let {name} use RMA. They can change that in RMA under Settings > Connected apps"
        )),
        _ => Err(format!(
            "{name} has to be allowed to use RMA first. Ask the user to allow it: RMA is showing the request, and it is also under Settings > Connected apps. In a terminal it is `rma-cli mcp-app allow \"{name}\"`. Then try again"
        )),
    }
}

async fn handle_message(
    msg: Value,
    args: &McpArgs,
    policy: &McpPolicy,
    env: &EnvLookup,
    session: &mut Session,
) -> Option<Value> {
    let Some(obj) = msg.as_object() else {
        return Some(jsonrpc_error(Value::Null, -32600, "Invalid Request"));
    };
    let id = obj.get("id").cloned();
    let method = obj.get("method").and_then(Value::as_str).unwrap_or("");
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    let is_notification = id.is_none()
        || (id.as_ref().is_some_and(Value::is_null) && method.starts_with("notifications/"));
    if is_notification {
        return None;
    }
    let id = id.unwrap_or(Value::Null);
    if method.is_empty() {
        return Some(jsonrpc_error(id, -32600, "Missing method"));
    }

    match method {
        "initialize" => {
            session.app = app_name(&params);
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL);
            let negotiated = if SUPPORTED_PROTOCOLS.contains(&requested) {
                requested
            } else {
                DEFAULT_PROTOCOL
            };
            Some(jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false }
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "title": SERVER_TITLE,
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": SERVER_INSTRUCTIONS
                }),
            ))
        }
        "ping" => Some(jsonrpc_ok(id, json!({}))),
        "tools/list" => Some(jsonrpc_ok(
            id,
            json!({ "tools": tools::visible_tools(policy) }),
        )),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let tool_args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if let Some(offline) = tools::call_offline_tool(tool_name, &tool_args, policy) {
                return Some(jsonrpc_ok(id, offline));
            }
            let (client, policy) = match allowed(session, args, policy, env).await {
                Ok(allowed) => allowed,
                Err(err) => return Some(jsonrpc_ok(id, tools::err_result(err))),
            };
            let result = Box::pin(tools::call_tool(
                client, env, &policy, tool_name, &tool_args,
            ))
            .await;
            Some(jsonrpc_ok(id, result))
        }
        "resources/list" => Some(jsonrpc_ok(
            id,
            json!({ "resources": list_resources(policy) }),
        )),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            let (client, policy) = match allowed(session, args, policy, env).await {
                Ok(allowed) => allowed,
                Err(err) => return Some(jsonrpc_error(id, -32000, &err)),
            };
            match Box::pin(read_resource(client, &policy, uri)).await {
                Ok(val) => Some(jsonrpc_ok(
                    id,
                    json!({
                        "contents": [{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": compact::fitted(&val, policy.max_output_bytes),
                        }]
                    }),
                )),
                Err(err) => Some(jsonrpc_error(id, -32602, &err)),
            }
        }
        "prompts/list" => Some(jsonrpc_ok(id, json!({ "prompts": [] }))),
        _ => Some(jsonrpc_error(
            id,
            -32601,
            &format!("Method not found: {method}"),
        )),
    }
}

fn list_resources(policy: &McpPolicy) -> Vec<Value> {
    let mut resources = Vec::new();
    if policy.allows_domain(Domain::System) && policy.has_scope("machines:read") {
        resources.push(json!({
            "uri": "rma://status",
            "name": "RMA Daemon Status",
            "mimeType": "application/json",
            "description": "Live local daemon status and available agent harnesses."
        }));
        resources.push(json!({
            "uri": "rma://openapi",
            "name": "RMA OpenAPI 3.1.0 Spec",
            "mimeType": "application/json",
            "description": "Full local daemon HTTP API specification."
        }));
    }
    if policy.allows_domain(Domain::Devices) && policy.has_scope("machines:read") {
        resources.push(json!({
            "uri": "rma://devices",
            "name": "RMA Devices",
            "mimeType": "application/json",
            "description": "Local computer, linked Cloud mesh devices, and configured machines."
        }));
    }
    if policy.allows_domain(Domain::Chats) && policy.has_scope("chats:read") {
        resources.push(json!({
            "uri": "rma://chats",
            "name": "RMA Chats",
            "mimeType": "application/json",
            "description": "Current local and synced RMA chats."
        }));
    }
    resources
}

async fn read_resource(
    client: &DaemonClient,
    policy: &McpPolicy,
    uri: &str,
) -> Result<Value, String> {
    match uri {
        "rma://status" => {
            if !policy.allows_domain(Domain::System) || !policy.has_scope("machines:read") {
                return Err("permission denied for rma://status".into());
            }
            let (daemon, caps) = tokio::join!(client.daemon_status(), client.capabilities());
            Ok(json!({
                "daemon": daemon.ok(),
                "capabilities": caps.map_err(|e| e.to_string())?,
            }))
        }
        "rma://devices" => {
            if !policy.allows_domain(Domain::Devices) || !policy.has_scope("machines:read") {
                return Err("permission denied for rma://devices".into());
            }
            let (cloud, machines) =
                tokio::join!(client.list_cloud_devices(), client.list_machines());
            Ok(json!({
                "cloud_devices": cloud.ok(),
                "machines": machines.ok(),
            }))
        }
        "rma://chats" => {
            if !policy.allows_domain(Domain::Chats) || !policy.has_scope("chats:read") {
                return Err("permission denied for rma://chats".into());
            }
            client.list_chats().await.map_err(|e| e.to_string())
        }
        "rma://openapi" => {
            if !policy.allows_domain(Domain::System) || !policy.has_scope("machines:read") {
                return Err("permission denied for rma://openapi".into());
            }
            client.openapi().await.map_err(|e| e.to_string())
        }
        other => Err(format!("unknown resource URI '{other}'")),
    }
}
