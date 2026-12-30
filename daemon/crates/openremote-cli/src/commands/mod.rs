//! Top-level `clap` CLI definition, domain/access classification, shared
//! execution engine (powering both `rma-cli` and `rma-mcp`), and live help
//! introspection.

pub mod automation;
pub mod chat;
pub mod daemon;
pub mod extend;
pub mod infra;
pub mod mcp_app;
pub mod ops;
mod server;
pub mod team;

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use serde_json::json;

use crate::client::{ClientError, DaemonClient};
use crate::config::{
    CliConfig, ConfigError, ENV_DEVICE, ENV_RMA_DEVICE, EnvLookup, ResolveOptions,
};
use crate::format::{CommandOutput, OutputFormat};
use crate::mcp::McpArgs;
use crate::resolve::{ResolveError, resolve_device_id};

/// Logical feature domain of a command (used for MCP `--allow-domains` /
/// `--deny-domains` and scope enforcement).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Domain {
    System,
    Daemon,
    Chats,
    Approvals,
    Devices,
    Cloud,
    Machines,
    Apps,
    Acp,
    Endpoints,
    Projects,
    Bots,
    Automations,
    Plugins,
    Marketplaces,
    McpServers,
    Skills,
    Github,
    Browser,
    Teams,
    Pairing,
    Push,
    Api,
    McpApps,
    Meta,
}

impl Domain {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Daemon => "daemon",
            Self::Chats => "chats",
            Self::Approvals => "approvals",
            Self::Devices => "devices",
            Self::Cloud => "cloud",
            Self::Machines => "machines",
            Self::Apps => "apps",
            Self::Acp => "acp",
            Self::Endpoints => "endpoints",
            Self::Projects => "projects",
            Self::Bots => "bots",
            Self::Automations => "automations",
            Self::Plugins => "plugins",
            Self::Marketplaces => "marketplaces",
            Self::McpServers => "mcp-servers",
            Self::Skills => "skills",
            Self::Github => "github",
            Self::Browser => "browser",
            Self::Teams => "teams",
            Self::Pairing => "pairing",
            Self::Push => "push",
            Self::Api => "api",
            Self::McpApps => "mcp-apps",
            Self::Meta => "meta",
        }
    }

    pub fn parse_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "system" => Some(Self::System),
            "daemon" => Some(Self::Daemon),
            "chat" | "chats" => Some(Self::Chats),
            "approval" | "approvals" => Some(Self::Approvals),
            "device" | "devices" => Some(Self::Devices),
            "cloud" => Some(Self::Cloud),
            "machine" | "machines" => Some(Self::Machines),
            "app" | "apps" | "harness" | "harnesses" => Some(Self::Apps),
            "acp" => Some(Self::Acp),
            "endpoint" | "endpoints" => Some(Self::Endpoints),
            "project" | "projects" => Some(Self::Projects),
            "bot" | "bots" => Some(Self::Bots),
            "automation" | "automations" => Some(Self::Automations),
            "plugin" | "plugins" => Some(Self::Plugins),
            "marketplace" | "marketplaces" => Some(Self::Marketplaces),
            "mcp-server" | "mcp-servers" | "mcp_servers" => Some(Self::McpServers),
            "skill" | "skills" => Some(Self::Skills),
            "github" => Some(Self::Github),
            "browser" => Some(Self::Browser),
            "team" | "teams" => Some(Self::Teams),
            "pair" | "pairing" => Some(Self::Pairing),
            "push" => Some(Self::Push),
            "api" => Some(Self::Api),
            "mcp-app" | "mcp-apps" | "mcp_apps" => Some(Self::McpApps),
            "meta" => Some(Self::Meta),
            _ => None,
        }
    }
}

/// Access class of a command for uniform MCP scope & `--read-only` checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessKind {
    Read,
    Write,
    Control,
    Approval,
}

impl AccessKind {
    pub fn is_mutating(self) -> bool {
        !matches!(self, Self::Read)
    }
}

/// Static classification attached to every parsed CLI command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMeta {
    pub domain: Domain,
    pub access: AccessKind,
    pub target_chat: Option<String>,
    /// The permission it needs, when that is not the one its domain and
    /// access come down to.
    pub scope: Option<&'static str>,
}

impl CommandMeta {
    pub fn new(domain: Domain, access: AccessKind) -> Self {
        Self {
            domain,
            access,
            target_chat: None,
            scope: None,
        }
    }

    pub fn needing(mut self, scope: &'static str) -> Self {
        self.scope = Some(scope);
        self
    }

    pub fn with_chat(mut self, chat: Option<String>) -> Self {
        self.target_chat = chat;
        self
    }
}

/// Global options accepted before or after any subcommand.
#[derive(Args, Debug, Clone, Default)]
pub struct GlobalArgs {
    /// Emit machine-readable pretty JSON (shorthand for `--output json`).
    #[arg(long, global = true)]
    pub json: bool,

    /// Output format: human (default), json, jsonl, or quiet.
    #[arg(long, short = 'o', value_enum, global = true)]
    pub output: Option<OutputFormat>,

    /// Emit minimal IDs/values only (shorthand for `--output quiet`).
    #[arg(long, short = 'q', global = true)]
    pub quiet: bool,

    /// Daemon base URL (overrides RMA_API_URL / OPENREMOTE_API_URL).
    #[arg(long, global = true)]
    pub url: Option<String>,

    /// Bearer token (overrides RMA_TOKEN / OPENREMOTE_TOKEN).
    #[arg(long, global = true)]
    pub token: Option<String>,

    /// Daemon data folder (overrides RMA_DATA_DIR / OPENREMOTE_DATA_DIR).
    #[arg(long, global = true)]
    pub data_dir: Option<PathBuf>,

    /// Target a linked OpenRemote Cloud device by name, UUID, or prefix (or 'local').
    #[arg(long, short = 'd', global = true)]
    pub device: Option<String>,

    /// Explicit client idempotency request_id for mutating calls.
    #[arg(long, global = true)]
    pub request_id: Option<String>,

    /// Do not auto-start a local standalone daemon if none is running.
    #[arg(long, global = true)]
    pub no_autostart: bool,
}

impl GlobalArgs {
    pub fn effective_output(&self) -> OutputFormat {
        if let Some(explicit) = self.output {
            explicit
        } else if self.json {
            OutputFormat::Json
        } else if self.quiet {
            OutputFormat::Quiet
        } else {
            OutputFormat::Human
        }
    }
}

/// Command-line interface for RMA (Remote Management for Agents).
#[derive(Parser, Debug, Clone)]
#[command(
    name = "rma-cli",
    version = env!("CARGO_PKG_VERSION"),
    about = "Command-line interface for RMA (Remote Management for Agents)",
    long_about = "Control local and Cloud-linked RMA daemons, agent chats, approvals, projects, bots, automations, plugins, skills, browser, and local stdio MCP.",
    propagate_version = true
)]
pub struct Cli {
    #[command(flatten)]
    pub globals: GlobalArgs,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Command {
    /// Quick unauthenticated liveness check (`GET /healthz`).
    Health,
    /// High-level summary of the local RMA daemon, available Apps, chats, and Cloud devices.
    Status,
    /// List daemon version and probed agent Apps/harnesses (`GET /capabilities`).
    Capabilities,
    /// Export redacted local diagnostics (`GET /diagnostics`).
    Diagnostics,
    /// Trigger a local state backup (`POST /state/backup`).
    Backup,
    /// Print the daemon's OpenAPI 3.1.0 specification (`GET /openapi.json`).
    Openapi,
    /// Inspect an idempotent mutation receipt (`GET /receipts/{request_id}`).
    Receipt { request_id: String },
    /// Print bundled third-party license notices (`GET /notices`).
    Notices,
    /// Manage the local standalone RMA daemon (`start`, `stop`, `status`, `ensure`, `info`).
    Daemon {
        #[command(subcommand)]
        cmd: daemon::DaemonCommand,
    },
    /// Manage agent chats, prompts, queues, waits, streaming tail, snapshots, fork, and revert.
    #[command(visible_alias = "chats")]
    Chat {
        #[command(subcommand)]
        cmd: chat::ChatCommand,
    },
    /// List and answer pending tool permission approvals and agent questions.
    #[command(visible_alias = "approvals")]
    Approval {
        #[command(subcommand)]
        cmd: chat::ApprovalCommand,
    },
    /// List and manage linked OpenRemote Cloud mesh devices.
    #[command(visible_alias = "devices")]
    Device {
        #[command(subcommand)]
        cmd: infra::DeviceCommand,
    },
    /// Manage OpenRemote Cloud sign-in, trust policy, enrollments, and Teams.
    Cloud {
        #[command(subcommand)]
        cmd: infra::CloudCommand,
    },
    /// Manage local and SSH machines.
    #[command(visible_alias = "machines")]
    Machine {
        #[command(subcommand)]
        cmd: infra::MachineCommand,
    },
    /// Inspect and configure agent Apps/harnesses, models, sign-in, and managed accounts.
    #[command(visible_alias = "apps", alias = "harness", alias = "harnesses")]
    App {
        #[command(subcommand)]
        cmd: infra::AppCommand,
    },
    /// List and save declarative ACP harnesses.
    Acp {
        #[command(subcommand)]
        cmd: infra::AcpCommand,
    },
    /// Manage custom model endpoints.
    #[command(visible_alias = "endpoints")]
    Endpoint {
        #[command(subcommand)]
        cmd: infra::EndpointCommand,
    },
    /// Manage registered project folders.
    #[command(visible_alias = "projects")]
    Project {
        #[command(subcommand)]
        cmd: infra::ProjectCommand,
    },
    /// Manage local RMA Bots, soul/memory documents, ACLs, connectors, guards, and activity.
    #[command(visible_alias = "bots")]
    Bot {
        #[command(subcommand)]
        cmd: automation::BotCommand,
    },
    /// Manage automation rules and webhooks.
    #[command(visible_alias = "automations")]
    Automation {
        #[command(subcommand)]
        cmd: automation::AutomationCommand,
    },
    /// Manage installed plugins, staging, settings, and plugin requests.
    #[command(visible_alias = "plugins")]
    Plugin {
        #[command(subcommand)]
        cmd: extend::PluginCommand,
    },
    /// Manage plugin marketplaces and discovery catalog.
    #[command(visible_alias = "marketplaces")]
    Marketplace {
        #[command(subcommand)]
        cmd: extend::MarketplaceCommand,
    },
    /// Manage external MCP servers configured inside RMA.
    #[command(visible_alias = "mcp-servers")]
    McpServer {
        #[command(subcommand)]
        cmd: extend::McpServerCommand,
    },
    /// See and choose which apps may use RMA through `rma-mcp`.
    #[command(visible_alias = "mcp-apps")]
    McpApp {
        #[command(subcommand)]
        cmd: mcp_app::McpAppCommand,
    },
    /// List and toggle discovered `SKILL.md` skills.
    #[command(visible_alias = "skills")]
    Skill {
        #[command(subcommand)]
        cmd: extend::SkillCommand,
    },
    /// Inspect GitHub issues, PRs, CI checks, comments, and fix prompts.
    Github {
        #[command(subcommand)]
        cmd: ops::GithubCommand,
    },
    /// Inspect and drive RMA's built-in browser (live tabs require the RMA desktop GUI).
    Browser {
        #[command(subcommand)]
        cmd: ops::BrowserCommand,
    },
    /// Manage agent team settings, cross-harness workers, worktrees, and skill.
    #[command(visible_alias = "teams", alias = "agents")]
    Team {
        #[command(subcommand)]
        cmd: team::TeamCommand,
    },
    /// Manage QR/link guest pairing invites and paired phones.
    Pair(ops::PairArgs),
    /// Manage zero-knowledge push subscriptions and trigger policy.
    Push {
        #[command(subcommand)]
        cmd: ops::PushCommand,
    },
    /// Call any RMA daemon HTTP endpoint directly (`rma-cli api GET /capabilities`).
    Api(ops::ApiArgs),
    /// Generate shell completion scripts (`bash`, `zsh`, `fish`, `powershell`, `elvish`).
    Completions(ops::CompletionsArgs),
    /// Run the local stdio MCP server (`rma-mcp`) directly.
    Mcp(McpArgs),
}

impl Command {
    pub fn meta(&self) -> CommandMeta {
        match self {
            Self::Health
            | Self::Status
            | Self::Capabilities
            | Self::Diagnostics
            | Self::Openapi
            | Self::Receipt { .. }
            | Self::Notices => CommandMeta::new(Domain::System, AccessKind::Read),
            Self::Backup => CommandMeta::new(Domain::System, AccessKind::Write),
            Self::Daemon { cmd } => cmd.meta(),
            Self::Chat { cmd } => cmd.meta(),
            Self::Approval { cmd } => cmd.meta(),
            Self::Device { cmd } => cmd.meta(),
            Self::Cloud { cmd } => cmd.meta(),
            Self::Machine { cmd } => cmd.meta(),
            Self::App { cmd } => cmd.meta(),
            Self::Acp { cmd } => cmd.meta(),
            Self::Endpoint { cmd } => cmd.meta(),
            Self::Project { cmd } => cmd.meta(),
            Self::Bot { cmd } => cmd.meta(),
            Self::Automation { cmd } => cmd.meta(),
            Self::Plugin { cmd } => cmd.meta(),
            Self::Marketplace { cmd } => cmd.meta(),
            Self::McpServer { cmd } => cmd.meta(),
            Self::McpApp { cmd } => cmd.meta(),
            Self::Skill { cmd } => cmd.meta(),
            Self::Github { cmd } => cmd.meta(),
            Self::Browser { cmd } => cmd.meta(),
            Self::Team { cmd } => cmd.meta(),
            Self::Pair(args) => args.meta(),
            Self::Push { cmd } => cmd.meta(),
            Self::Api(args) => args.meta(),
            Self::Completions(_) | Self::Mcp(_) => CommandMeta::new(Domain::Meta, AccessKind::Read),
        }
    }

    pub fn requires_token(&self) -> bool {
        !matches!(
            self,
            Self::Health
                | Self::Daemon { .. }
                | Self::Completions(_)
                | Self::Mcp(_)
                | Self::Team {
                    cmd: team::TeamCommand::Skill
                }
        )
    }

    pub fn allow_autostart(&self) -> bool {
        !matches!(
            self,
            Self::Health
                | Self::Daemon { .. }
                | Self::Completions(_)
                | Self::Mcp(_)
                | Self::Team {
                    cmd: team::TeamCommand::Skill
                }
        )
    }
}

/// Execution context shared across all command handlers (both CLI and MCP).
pub struct ExecContext {
    pub client: DaemonClient,
    pub env: EnvLookup,
    pub is_tty: bool,
    pub request_id: Option<String>,
    pub output_format: OutputFormat,
}

/// Errors produced while executing a parsed CLI command.
#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Client(#[from] ClientError),
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error("{0}")]
    PolicyDenied(String),
}

impl ExecError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::PolicyDenied(_) => 3,
            Self::Resolve(ResolveError::NotFound { .. }) => 4,
            Self::Resolve(ResolveError::Ambiguous { .. }) => 2,
            Self::Resolve(ResolveError::Client(err)) | Self::Client(err) => err.exit_code(),
            Self::Config(_) => 1,
        }
    }
}

/// Build and cache the root `clap::Command` once per process.
///
/// The full RMA command tree has 30+ subcommands and ~150 leaf commands; in
/// unoptimized Windows debug builds, constructing the derived `clap::Command`
/// uses several hundred KiB of stack frame, which can overflow Windows' 1 MiB
/// default main-thread stack if called from inside an async runtime. Building
/// it once on a dedicated 8 MiB thread avoids stack overflow everywhere and
/// makes repeated `rma_cli_help` / `rma_cli_exec` calls nearly free.
fn cli_command() -> clap::Command {
    static CACHED: OnceLock<clap::Command> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("rma-cli-clap-init".into())
                .stack_size(8 * 1024 * 1024)
                .spawn(Cli::command)
                .ok()
                .and_then(|handle| handle.join().ok())
                .unwrap_or_else(Cli::command)
        })
        .clone()
}

/// Render clap help text for the root CLI or any nested subcommand path (used
/// by `rma-mcp`'s `rma_cli_help` tool so agents can discover any command on
/// demand without loading 100+ schemas upfront).
pub fn render_command_help(path: &[String]) -> Result<String, String> {
    let mut cmd = cli_command();
    for seg in path {
        let trimmed = seg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let next = cmd
            .get_subcommands()
            .find(|sub| {
                sub.get_name().eq_ignore_ascii_case(trimmed)
                    || sub
                        .get_all_aliases()
                        .any(|a| a.eq_ignore_ascii_case(trimmed))
            })
            .cloned()
            .ok_or_else(|| format!("unknown subcommand '{trimmed}'"))?;
        cmd = next;
    }
    Ok(cmd.render_long_help().to_string())
}

/// Parse an argv slice (WITHOUT binary name at index 0) using `clap`.
pub fn parse_cli_args(bin_name: &str, raw: &[String]) -> Result<Cli, clap::Error> {
    let mut argv = Vec::with_capacity(raw.len() + 1);
    argv.push(bin_name.to_string());
    argv.extend(raw.iter().cloned());
    let mut cmd = cli_command().bin_name(bin_name.to_string());
    let mut matches = cmd.try_get_matches_from_mut(argv)?;
    Cli::from_arg_matches_mut(&mut matches).map_err(|err| err.format(&mut cmd))
}

/// Execute a parsed [`Command`] against an already-constructed [`ExecContext`].
/// Used directly by BOTH `rma-cli` and `rma-mcp`'s in-process `rma_cli_exec`.
pub async fn execute_command(
    command: Command,
    ctx: &ExecContext,
    stdout: &mut dyn Write,
) -> Result<Option<CommandOutput>, ExecError> {
    match command {
        Command::Health => Ok(Some(Box::pin(daemon::run_health(ctx)).await?)),
        Command::Status => Ok(Some(Box::pin(daemon::run_status(ctx)).await?)),
        Command::Capabilities => Ok(Some(Box::pin(daemon::run_capabilities(ctx)).await?)),
        Command::Diagnostics => Ok(Some(Box::pin(daemon::run_diagnostics(ctx)).await?)),
        Command::Backup => Ok(Some(Box::pin(daemon::run_backup(ctx)).await?)),
        Command::Openapi => Ok(Some(Box::pin(daemon::run_openapi(ctx)).await?)),
        Command::Receipt { request_id } => {
            Ok(Some(Box::pin(daemon::run_receipt(ctx, request_id)).await?))
        }
        Command::Notices => Ok(Some(Box::pin(daemon::run_notices(ctx)).await?)),
        Command::Daemon { cmd } => {
            let cfg = ctx.client.config_snapshot().await;
            let out = Box::pin(daemon::run_daemon_command(
                cmd,
                if cfg.url_from_port_file {
                    None
                } else {
                    Some(cfg.base_url.as_str())
                },
                cfg.token(),
                Some(&cfg.data_dir),
                &ctx.env,
                ctx.is_tty,
            ))
            .await?;
            Ok(Some(out))
        }
        Command::Chat { cmd } => Box::pin(chat::run_chat(cmd, ctx, stdout)).await,
        Command::Approval { cmd } => Ok(Some(Box::pin(chat::run_approval(cmd, ctx)).await?)),
        Command::Device { cmd } => Ok(Some(Box::pin(infra::run_device(cmd, ctx)).await?)),
        Command::Cloud { cmd } => Ok(Some(Box::pin(infra::run_cloud(cmd, ctx)).await?)),
        Command::Machine { cmd } => Ok(Some(Box::pin(infra::run_machine(cmd, ctx)).await?)),
        Command::App { cmd } => Ok(Some(Box::pin(infra::run_app(cmd, ctx)).await?)),
        Command::Acp { cmd } => Ok(Some(Box::pin(infra::run_acp(cmd, ctx)).await?)),
        Command::Endpoint { cmd } => Ok(Some(Box::pin(infra::run_endpoint(cmd, ctx)).await?)),
        Command::Project { cmd } => Ok(Some(Box::pin(infra::run_project(cmd, ctx)).await?)),
        Command::Bot { cmd } => Ok(Some(Box::pin(automation::run_bot(cmd, ctx)).await?)),
        Command::Automation { cmd } => {
            Ok(Some(Box::pin(automation::run_automation(cmd, ctx)).await?))
        }
        Command::Plugin { cmd } => Ok(Some(Box::pin(extend::run_plugin(cmd, ctx)).await?)),
        Command::Marketplace { cmd } => {
            Ok(Some(Box::pin(extend::run_marketplace(cmd, ctx)).await?))
        }
        Command::McpServer { cmd } => Ok(Some(Box::pin(extend::run_mcp_server(cmd, ctx)).await?)),
        Command::McpApp { cmd } => Ok(Some(Box::pin(mcp_app::run_mcp_app(cmd, ctx)).await?)),
        Command::Skill { cmd } => Ok(Some(Box::pin(extend::run_skill(cmd, ctx)).await?)),
        Command::Github { cmd } => Ok(Some(Box::pin(ops::run_github(cmd, ctx)).await?)),
        Command::Browser { cmd } => Ok(Some(Box::pin(ops::run_browser(cmd, ctx)).await?)),
        Command::Team { cmd } => Ok(Some(Box::pin(team::run_team(cmd, ctx)).await?)),
        Command::Pair(args) => Ok(Some(Box::pin(ops::run_pair(args, ctx)).await?)),
        Command::Push { cmd } => Ok(Some(Box::pin(ops::run_push(cmd, ctx)).await?)),
        Command::Api(args) => Ok(Some(Box::pin(ops::run_api(args, ctx)).await?)),
        Command::Completions(args) => {
            let mut cmd = cli_command();
            let mut buf = Vec::new();
            clap_complete::generate(args.shell, &mut cmd, "rma-cli", &mut buf);
            let script = String::from_utf8_lossy(&buf).into_owned();
            Ok(Some(
                CommandOutput::new(json!({ "shell": args.shell.to_string(), "script": script }))
                    .with_human(script),
            ))
        }
        Command::Mcp(_) => Err(ExecError::Usage(
            "`rma-cli mcp` must be run as a top-level stdio server".into(),
        )),
    }
}

/// Execute one CLI invocation from raw argv (without argv[0]) and return the
/// process exit code.
pub async fn run_cli(
    bin_name: &str,
    args: &[String],
    env: &EnvLookup,
    is_tty: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> u8 {
    // Empty invocation prints help cleanly with exit 0 (matching CLI ergonomics
    // and existing `openremote` tests).
    if args.is_empty() {
        let mut cmd = cli_command().bin_name(bin_name.to_string());
        let _ = write!(stdout, "{}", cmd.render_help());
        return 0;
    }

    // Not one of the commands below: it is told of only to a chat that may.
    if args[0] == "server" {
        return Box::pin(server::run(bin_name, &args[1..], env, stdout, stderr)).await;
    }

    let parsed = match parse_cli_args(bin_name, args) {
        Ok(cli) => cli,
        Err(err) => {
            use clap::error::ErrorKind;
            match err.kind() {
                ErrorKind::DisplayHelp => {
                    let _ = write!(stdout, "{err}");
                    return 0;
                }
                ErrorKind::DisplayVersion => {
                    let json_mode = args.iter().any(|a| a == "--json");
                    if json_mode {
                        let _ = writeln!(
                            stdout,
                            "{}",
                            json!({ "name": bin_name, "version": env!("CARGO_PKG_VERSION") })
                        );
                    } else {
                        let _ = writeln!(stdout, "{bin_name} {}", env!("CARGO_PKG_VERSION"));
                    }
                    return 0;
                }
                _ => {
                    let _ = write!(stderr, "{err}");
                    return 2;
                }
            }
        }
    };

    let format = parsed.globals.effective_output();

    // `rma-cli mcp` takes over stdio directly as the local MCP server.
    if let Command::Mcp(mut mcp_args) = parsed.command {
        if mcp_args.url.is_none() {
            mcp_args.url = parsed.globals.url;
        }
        if mcp_args.token.is_none() {
            mcp_args.token = parsed.globals.token;
        }
        if mcp_args.data_dir.is_none() {
            mcp_args.data_dir = parsed.globals.data_dir;
        }
        if parsed.globals.no_autostart {
            mcp_args.no_autostart = true;
        }
        return Box::pin(crate::mcp::run_stdio_server(mcp_args, env)).await;
    }

    // `completions` and `team skill` need no daemon connection.
    if let Command::Completions(comp_args) = parsed.command {
        let mut cmd = cli_command();
        clap_complete::generate(comp_args.shell, &mut cmd, bin_name, stdout);
        return 0;
    }
    if matches!(
        parsed.command,
        Command::Team {
            cmd: team::TeamCommand::Skill
        }
    ) {
        let out = CommandOutput::new(json!({ "skill": team::TEAM_SKILL_MD }))
            .with_human(team::TEAM_SKILL_MD.to_string());
        out.write_to(format, stdout);
        return 0;
    }

    // `daemon` subcommands manage discovery & startup directly.
    if let Command::Daemon { cmd } = parsed.command {
        match Box::pin(daemon::run_daemon_command(
            cmd,
            parsed.globals.url.as_deref(),
            parsed.globals.token.as_deref(),
            parsed.globals.data_dir.as_deref(),
            env,
            is_tty,
        ))
        .await
        {
            Ok(output) => {
                output.write_to(format, stdout);
                return 0;
            }
            Err(err) => {
                emit_error(bin_name, &err, format, stdout, stderr);
                return err.exit_code();
            }
        }
    }

    let opts = ResolveOptions {
        url: parsed.globals.url.as_deref(),
        token: parsed.globals.token.as_deref(),
        data_dir: parsed.globals.data_dir.as_deref(),
        require_token: parsed.command.requires_token(),
        autostart: !parsed.globals.no_autostart && parsed.command.allow_autostart(),
    };

    let config = match Box::pin(CliConfig::resolve_or_autostart(opts, env)).await {
        Ok((cfg, _)) => cfg,
        Err(err) => {
            let wrapped = ExecError::Config(err);
            emit_error(bin_name, &wrapped, format, stdout, stderr);
            return wrapped.exit_code();
        }
    };

    let mut client = DaemonClient::new(config);

    // Resolve `--device` / `RMA_DEVICE` / `OPENREMOTE_DEVICE` if specified.
    let device_selector = parsed
        .globals
        .device
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| env.get_first(&[ENV_RMA_DEVICE, ENV_DEVICE]));
    if let Some(sel) = device_selector {
        match resolve_device_id(&client, &sel).await {
            Ok(Some(dev_id)) => client = client.for_device(Some(dev_id)),
            Ok(None) => {}
            Err(err) => {
                let wrapped = ExecError::Resolve(err);
                emit_error(bin_name, &wrapped, format, stdout, stderr);
                return wrapped.exit_code();
            }
        }
    }

    let ctx = ExecContext {
        client,
        env: env.clone(),
        is_tty,
        request_id: parsed.globals.request_id,
        output_format: format,
    };

    match Box::pin(execute_command(parsed.command, &ctx, stdout)).await {
        Ok(Some(output)) => {
            output.write_to(format, stdout);
            match &output.failure {
                // The output above already carries the facts (as fields in
                // JSON); stderr says them in words in every format.
                Some(failure) => {
                    let _ = writeln!(stderr, "{bin_name}: {}", failure.message);
                    failure.exit_code
                }
                None => 0,
            }
        }
        Ok(None) => 0,
        Err(err) => {
            emit_error(bin_name, &err, format, stdout, stderr);
            err.exit_code()
        }
    }
}

fn emit_error(
    bin_name: &str,
    err: &ExecError,
    format: OutputFormat,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) {
    if matches!(format, OutputFormat::Json | OutputFormat::Jsonl) {
        let payload = match err {
            ExecError::Client(ClientError::HttpStatus {
                status,
                message,
                body,
                ..
            }) => json!({
                "ok": false,
                "status": status,
                "error": message,
                "detail": body,
            }),
            other => json!({
                "ok": false,
                "error": other.to_string(),
            }),
        };
        let _ = writeln!(stdout, "{payload}");
    } else {
        let _ = writeln!(stderr, "{bin_name}: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_futures_stay_small_for_windows_main_stack() {
        let args: Vec<String> = Vec::new();
        let env = EnvLookup::from_pairs([]);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let cli_fut = run_cli("rma-cli", &args, &env, false, &mut out, &mut err);
        assert!(
            std::mem::size_of_val(&cli_fut) < 16_384,
            "run_cli future too large: {} bytes",
            std::mem::size_of_val(&cli_fut)
        );
        drop(cli_fut);

        let mcp_fut = crate::mcp::run_stdio_server(McpArgs::default(), &env);
        assert!(
            std::mem::size_of_val(&mcp_fut) < 16_384,
            "run_stdio_server future too large: {} bytes",
            std::mem::size_of_val(&mcp_fut)
        );
    }
}
