//! Agent Client Protocol (ACP) harness driver.
//!
//! Speaks JSON-RPC 2.0 newline-delimited messages over a persistent child
//! process's stdio (`initialize`, `session/new`, `session/load`,
//! `session/prompt`, `session/cancel`, `session/update` notifications, and
//! `session/request_permission` requests). Any ACP-compliant coding agent CLI
//! can be added declaratively in `<data_dir>/acp-harnesses.json` without a
//! bespoke driver crate.
//!
//! Prompts always ride JSON-RPC on stdin, never process argv. Child stdout and
//! stderr use `openremote_harness::LineReader` so over-long lines drop cleanly
//! and invalid UTF-8 decodes lossily instead of exhausting memory or breaking
//! the session.

pub mod apps;
pub mod config;
mod connection;
pub mod driver;
pub mod protocol;

/// The provider an added Kilo Code account's models are served by. Kilo's own,
/// `kilo`, uses the login Kilo keeps for the whole machine, whatever key it is
/// given.
///
/// Kilo merges what a project's own settings say about a provider into ours:
/// other headers, or another package that gets the key. So the name has the
/// account's ID in it, which no project can know.
pub fn kilo_account_provider(home: &std::path::Path) -> String {
    let account = home.file_name().unwrap_or_default().to_string_lossy();
    format!("rma-kilo-{account}")
}

pub use config::{
    ACP_HARNESSES_FILE, AcpHarnessConfig, ConfigError, RESERVED_HARNESS_IDS, builtin_presets,
    config_path, find_preset, is_reserved_id, load_from_data_dir, load_from_path, resolve_command,
};
pub use driver::Driver;
pub use openremote_harness::{DriverError, DriverEvent, Resolution, SpawnOptions};
pub use protocol::{AgentCapabilities, answer_outcome};
