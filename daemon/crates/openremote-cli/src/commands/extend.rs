//! Extensions management: plugins, marketplaces, configured MCP servers, and
//! cross-App skills (`SKILL.md`).

use clap::Subcommand;
use serde_json::{Value, json};

use crate::format::{CommandOutput, load_json_input, render_table};

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

// ---- Plugins ----

#[derive(Subcommand, Debug, Clone)]
pub enum PluginCommand {
    /// List installed plugins.
    List,
    /// Stage a plugin for review/installation from JSON (`--json-body` or `--file`).
    Stage {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Confirm and install a staged plugin.
    Install {
        stage_id: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Cancel a staged plugin install.
    Cancel { stage_id: String },
    /// Enable an installed plugin.
    Enable { id: String },
    /// Disable an installed plugin.
    Disable { id: String },
    /// Remove an installed plugin.
    Remove { id: String },
    /// Read a plugin's saved settings.
    SettingsGet { id: String },
    /// Update a plugin's settings from JSON.
    SettingsSet {
        id: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Invoke a plugin view/runtime request.
    Request {
        id: String,
        name: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Read a relative file shipped by an installed plugin.
    File { id: String, path: String },
}

impl PluginCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List | Self::SettingsGet { .. } | Self::File { .. } => AccessKind::Read,
            Self::Remove { .. } | Self::Install { .. } | Self::Stage { .. } => AccessKind::Control,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::Plugins, access)
    }
}

pub async fn run_plugin(cmd: PluginCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        PluginCommand::List => {
            let val = ctx.client.list_plugins().await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    vec![
                        p.get("id")
                            .or_else(|| p.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        p.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        p.get("marketplace")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        if p.get("enabled").and_then(Value::as_bool) == Some(true) {
                            "enabled"
                        } else {
                            "disabled"
                        }
                        .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "NAME", "MARKETPLACE", "STATE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        PluginCommand::Stage { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(ctx.client.stage_plugin(body).await?))
        }
        PluginCommand::Install {
            stage_id,
            json_body,
            file,
        } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .unwrap_or_else(|| json!({}));
            Ok(CommandOutput::new(
                ctx.client.install_staged_plugin(&stage_id, body).await?,
            ))
        }
        PluginCommand::Cancel { stage_id } => Ok(CommandOutput::new(
            ctx.client.cancel_staged_plugin(&stage_id).await?,
        )),
        PluginCommand::Enable { id } => {
            let val = ctx
                .client
                .set_plugin_enabled(&id, true, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("enabled plugin {id}")))
        }
        PluginCommand::Disable { id } => {
            let val = ctx
                .client
                .set_plugin_enabled(&id, false, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("disabled plugin {id}")))
        }
        PluginCommand::Remove { id } => {
            let val = ctx
                .client
                .remove_plugin(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("removed plugin {id}")))
        }
        PluginCommand::SettingsGet { id } => Ok(CommandOutput::new(
            ctx.client.get_plugin_settings(&id).await?,
        )),
        PluginCommand::SettingsSet {
            id,
            json_body,
            file,
        } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.save_plugin_settings(&id, body).await?,
            ))
        }
        PluginCommand::Request {
            id,
            name,
            json_body,
            file,
        } => {
            let params = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .unwrap_or_else(|| json!({}));
            Ok(CommandOutput::new(
                ctx.client.plugin_request(&id, &name, params).await?,
            ))
        }
        PluginCommand::File { id, path } => {
            let content = ctx.client.read_plugin_file(&id, &path).await?;
            Ok(
                CommandOutput::new(json!({ "id": id, "path": path, "content": content }))
                    .with_human(content),
            )
        }
    }
}

// ---- Marketplaces ----

#[derive(Subcommand, Debug, Clone)]
pub enum MarketplaceCommand {
    /// List configured plugin marketplaces.
    List,
    /// Show the combined marketplace discovery catalog.
    Catalog,
    /// Add a marketplace from JSON (`--json-body` or `--file`).
    Add {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Refresh one marketplace's cached catalog.
    Refresh { name: String },
    /// Enable a marketplace.
    Enable { name: String },
    /// Disable a marketplace.
    Disable { name: String },
    /// Remove a marketplace.
    Remove { name: String },
}

impl MarketplaceCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List | Self::Catalog => AccessKind::Read,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::Marketplaces, access)
    }
}

pub async fn run_marketplace(
    cmd: MarketplaceCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        MarketplaceCommand::List => {
            let val = ctx.client.list_marketplaces().await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| {
                    vec![
                        m.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        if m.get("enabled").and_then(Value::as_bool) == Some(true) {
                            "enabled"
                        } else {
                            "disabled"
                        }
                        .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["NAME", "STATE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        MarketplaceCommand::Catalog => {
            Ok(CommandOutput::new(ctx.client.marketplace_catalog().await?))
        }
        MarketplaceCommand::Add { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(ctx.client.add_marketplace(body).await?))
        }
        MarketplaceCommand::Refresh { name } => {
            let val = ctx.client.refresh_marketplace(&name).await?;
            Ok(CommandOutput::new(val).with_human(format!("refreshed marketplace {name}")))
        }
        MarketplaceCommand::Enable { name } => {
            let val = ctx.client.set_marketplace_enabled(&name, true).await?;
            Ok(CommandOutput::new(val).with_human(format!("enabled marketplace {name}")))
        }
        MarketplaceCommand::Disable { name } => {
            let val = ctx.client.set_marketplace_enabled(&name, false).await?;
            Ok(CommandOutput::new(val).with_human(format!("disabled marketplace {name}")))
        }
        MarketplaceCommand::Remove { name } => {
            let val = ctx.client.remove_marketplace(&name).await?;
            Ok(CommandOutput::new(val).with_human(format!("removed marketplace {name}")))
        }
    }
}

// ---- Configured MCP Servers inside RMA ----

#[derive(Subcommand, Debug, Clone)]
pub enum McpServerCommand {
    /// List MCP servers configured inside RMA.
    List,
    /// Register an MCP server entry inside RMA.
    Add {
        #[arg(long)]
        machine: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        detail: Option<String>,
        #[arg(long)]
        command: Option<String>,
        #[arg(long)]
        needs_key: bool,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Remove a configured MCP server.
    Remove { id: String },
    /// Enable a configured MCP server.
    Enable { id: String },
    /// Disable a configured MCP server.
    Disable { id: String },
    /// Acknowledge that a configured MCP server's key has been set.
    AckKey { id: String },
}

impl McpServerCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List => AccessKind::Read,
            Self::Remove { .. } => AccessKind::Control,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::McpServers, access)
    }
}

pub async fn run_mcp_server(
    cmd: McpServerCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        McpServerCommand::List => {
            let val = ctx.client.list_mcp_servers().await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| {
                    vec![
                        s.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        s.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        if s.get("enabled").and_then(Value::as_bool) == Some(true) {
                            "enabled"
                        } else {
                            "disabled"
                        }
                        .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "NAME", "STATE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        McpServerCommand::Add {
            machine,
            name,
            detail,
            command,
            needs_key,
            json_body,
            file,
        } => {
            let body = if let Some(b) =
                load_json_input(json_body.as_deref(), file.as_deref()).map_err(ExecError::Usage)?
            {
                b
            } else {
                let machine_id = match machine {
                    Some(m) => m,
                    None => {
                        let machines = ctx.client.list_machines().await?;
                        machines
                            .as_array()
                            .and_then(|arr| arr.first())
                            .and_then(|m| m.get("id"))
                            .and_then(Value::as_str)
                            .map(String::from)
                            .ok_or_else(|| {
                                ExecError::Usage(
                                    "pass --machine <id> (no local machine found)".into(),
                                )
                            })?
                    }
                };
                json!({
                    "machine": machine_id,
                    "name": name.ok_or_else(|| ExecError::Usage("--name is required".into()))?,
                    "detail": detail.unwrap_or_default(),
                    "command": command.ok_or_else(|| ExecError::Usage("--command is required".into()))?,
                    "needs_key": needs_key,
                })
            };
            Ok(CommandOutput::new(
                ctx.client
                    .create_mcp_server(body, ctx.request_id.as_deref())
                    .await?,
            ))
        }
        McpServerCommand::Remove { id } => {
            let val = ctx
                .client
                .remove_mcp_server(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("removed mcp-server {id}")))
        }
        McpServerCommand::Enable { id } => {
            let val = ctx
                .client
                .set_mcp_server_enabled(&id, true, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("enabled mcp-server {id}")))
        }
        McpServerCommand::Disable { id } => {
            let val = ctx
                .client
                .set_mcp_server_enabled(&id, false, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("disabled mcp-server {id}")))
        }
        McpServerCommand::AckKey { id } => {
            let val = ctx
                .client
                .acknowledge_mcp_server_key(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("acknowledged key for {id}")))
        }
    }
}

// ---- Skills ----

#[derive(Subcommand, Debug, Clone)]
pub enum SkillCommand {
    /// List discovered `SKILL.md` skills.
    List {
        /// Optional project path to include project-scoped skills.
        #[arg(long)]
        project: Option<String>,
        /// Filter scope: all, global, or project.
        #[arg(long)]
        scope: Option<String>,
    },
    /// Enable a skill globally or for one project.
    Enable {
        id: String,
        #[arg(long)]
        project: Option<String>,
    },
    /// Disable a skill globally or for one project.
    Disable {
        id: String,
        #[arg(long)]
        project: Option<String>,
    },
}

impl SkillCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List { .. } => AccessKind::Read,
            Self::Enable { .. } | Self::Disable { .. } => AccessKind::Write,
        };
        CommandMeta::new(Domain::Skills, access)
    }
}

pub async fn run_skill(cmd: SkillCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        SkillCommand::List { project, scope } => {
            let val = ctx
                .client
                .list_skills(project.as_deref(), scope.as_deref())
                .await?;
            let rows: Vec<Vec<String>> = val
                .get("skills")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|s| {
                    vec![
                        s.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        s.get("scope")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        if s.get("enabled").and_then(Value::as_bool) == Some(true) {
                            "enabled"
                        } else {
                            "disabled"
                        }
                        .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "SCOPE", "STATE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        SkillCommand::Enable { id, project } => {
            let val = ctx
                .client
                .toggle_skill(&id, true, project.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("enabled skill {id}")))
        }
        SkillCommand::Disable { id, project } => {
            let val = ctx
                .client
                .toggle_skill(&id, false, project.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("disabled skill {id}")))
        }
    }
}
