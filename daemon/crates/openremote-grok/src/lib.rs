//! Grok Build harness driver.
//!
//! Two ways to run it. [`AcpDriver`] keeps one `grok agent stdio` process per
//! chat and can ask the user before a tool runs. [`Driver`] is print mode, the
//! fallback for a Grok older than [`speaks_acp`] accepts.
//!
//! Print mode, as Grok's own headless guide documents it
//! (`~/.grok/docs/user-guide/14-headless-mode.md`, checked against grok
//! 1.0.77): `grok --output-format streaming-messages-json --prompt-file
//! <path>` - NDJSON in the Anthropic Messages wire (`system/init` with the
//! session id, model and slash commands; `assistant` content blocks of
//! text, thinking and `tool_use`; `user` frames of `tool_result`; a
//! `compact_boundary` system frame; `result` as the turn boundary) - the
//! same wire family Claude Code speaks. The prompt rides a file so chat
//! text never stands in an argv slot. **One process per prompt**;
//! continuation respawns with `--resume <session id>`.
//!
//! Honest limitation: print mode has no remote approval channel - approvals
//! are governed by its own `--permission-mode` words (`default acceptEdits
//! auto dontAsk bypassPermissions plan`), passed through verbatim.

pub mod acp;
pub mod auth;
pub mod config;
pub mod driver;
pub mod resolve;

use std::path::Path;

pub use acp::{AcpDriver, speaks_acp};
pub use driver::Driver;
pub use openremote_harness::{DriverError, DriverEvent, Resolution, SpawnOptions};

/// Find the Grok Build CLI. `override` wins (tests point it at the
/// fixture); otherwise `grok` on PATH, then `~/.grok/bin/grok(.exe)`.
pub fn resolve_grok(override_path: Option<&Path>) -> Resolution {
    resolve::resolve_impl(override_path.map(std::path::PathBuf::from))
}
