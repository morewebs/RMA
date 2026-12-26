//! OpenCode harness driver.
//!
//! OpenCode is an HTTP service, not a stdio protocol: the driver spawns
//! `opencode serve --port 0` per session (basic auth via
//! `OPENCODE_SERVER_PASSWORD`, username `opencode` - verified live
//! against opencode 1.18.21 and, for the desktop install, 2.1.2), creates
//! the session with `POST /api/session`, prompts with `POST …/prompt`,
//! and consumes `GET /api/event`. v1 frames events as `properties` and
//! ends a turn on `session.next.step.ended`; v2 frames them as `data`
//! and ends a turn on terminal `session.execution.*` events.
//! Permissions and questions are answered with OpenCode's own words
//! (`once | always | reject`; question answers as selected labels).

pub mod account;
mod background;
pub mod catalog;
pub mod commands;
mod connection;
pub mod driver;
pub mod http;
pub mod listen;
mod missed;
mod reader;
pub mod resolve;
mod shells;

pub use catalog::{models, models_on};
pub use commands::commands;
pub use driver::Driver;
pub use openremote_harness::{DriverError, DriverEvent, Resolution, SpawnOptions};
pub use resolve::{installs, newest};

/// OpenRemote stores OpenCode's provider and model together. The model
/// portion is opaque and can itself contain slashes (e.g. on gateways).
fn model_key(provider: &str, id: &str) -> String {
    format!("{provider}/{id}")
}
