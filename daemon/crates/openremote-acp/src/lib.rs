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
//!
//! Grok and Antigravity speak ACP with words of their own. A [`Profile`]
//! switches those on; without one the driver speaks standard ACP.

pub mod config;
mod dialect;
pub mod driver;
pub mod protocol;

pub use config::{
    ACP_HARNESSES_FILE, AcpHarnessConfig, ConfigError, RESERVED_HARNESS_IDS, builtin_presets,
    config_path, find_preset, is_reserved_id, load_from_data_dir, load_from_path, resolve_command,
};
pub use dialect::Profile;
pub use driver::{Driver, StartError, StartFailure};
pub use openremote_harness::{DriverError, DriverEvent, Resolution, SpawnOptions};
pub use protocol::{AgentCapabilities, answer_outcome};
