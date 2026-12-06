//! Command-line client for the local OpenRemote daemon.
//!
//! Resolves the daemon URL and bearer token from explicit flags, environment
//! variables (`OPENREMOTE_API_URL`, `OPENREMOTE_TOKEN`, `OPENREMOTE_DATA_DIR`),
//! or the daemon's local data folder (`<data_dir>/mcp-port` and
//! `<data_dir>/token`), then dispatches subcommands over loopback HTTP/1.1 and
//! SSE with optional machine-readable `--json` output.

pub mod cli;
pub mod client;
pub mod config;

pub use cli::{Command, GlobalOptions, ParsedArgs, parse_args, run, usage_text};
pub use client::{ClientError, DaemonClient, SseEvent};
pub use config::{CliConfig, ConfigError, EnvLookup, PORT_FILE, TOKEN_FILE};
