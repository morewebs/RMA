//! RMA CLI (`rma-cli`) and local stdio MCP server (`rma-mcp`) library.

pub mod client;
pub mod commands;
pub mod config;
pub mod events;
pub mod format;
pub mod mcp;
pub mod resolve;

use std::io::Write;

pub use client::{ClientError, DaemonClient, SendMode, SseEvent, SseParser, TurnWaitResult};
pub use commands::{Cli, Command, CommandMeta, Domain, ExecContext, ExecError, run_cli};
pub use config::{CliConfig, ConfigError, DaemonStartOutcome, EnvLookup, ResolveOptions};
pub use format::{CommandOutput, OutputFormat};
pub use mcp::{McpArgs, StandaloneMcpCli, run_stdio_server};

/// Legacy entrypoint preserved for compatibility with `openremote` binary callers.
pub async fn run(
    args: &[String],
    env: &EnvLookup,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> u8 {
    run_cli("openremote", args, env, false, stdout, stderr).await
}
