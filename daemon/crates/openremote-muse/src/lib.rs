//! Muse Code harness driver.
//!
//! Drives `muse serve`, the Muse Session Protocol (MSP): JSON-RPC 2.0 with
//! one JSON object per line on stdin and stdout. A chat is one process with
//! one session: `initialize`, then `session/start`, `session/resume` or
//! `session/fork`, turns through `turn/start`, and approvals and questions
//! that are answered with calls of their own (`approval/decide`,
//! `userInput/answer`). Written against the protocol Meta publishes in
//! `meta-models/muse-code-sdk` 1.5 (MIT), and its recorded exchanges.

mod account;
mod asks;
mod catalog;
mod driver;
mod events;
pub mod resolve;
mod rpc;
mod tool_hook;

use std::path::Path;

pub use account::{Account, Page, SignIn, account, sign_in, sign_out, usage};
pub use asks::{grants_more, one_time_yes};
pub use catalog::{commands, models_on};
pub use driver::Driver;
pub use openremote_harness::{DriverError, DriverEvent, Resolution, SpawnOptions};

/// Find the Muse Code CLI. `override` wins (tests point it at the fixture
/// agent); otherwise the folder its installer uses, then PATH.
pub fn resolve_muse(override_path: Option<&Path>) -> Resolution {
    resolve::resolve_impl(override_path.map(std::path::PathBuf::from))
}
