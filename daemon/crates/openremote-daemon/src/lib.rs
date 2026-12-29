//! The daemon library: registry, supervisor, HTTP API, SSE, phone pairing. The
//! binary in `main.rs` serves the same router as `app::serve` with the pairing
//! control routes merged in, because a socket decides who may call those, not a
//! header check.

// The OpenAPI document is one large `json!` literal.
#![recursion_limit = "256"]

pub mod adapt;
pub mod app;
mod app_accounts;
pub mod app_checks;
pub mod app_settings;
pub mod app_updates;
mod awake;
pub mod bots;
pub mod browser;
pub mod chat_context;
pub mod chat_git;
pub mod chat_hook;
mod chat_search;
pub mod chat_tasks;
pub mod cloud_http;
pub mod command_watch;
pub mod embedded;
pub mod features;
pub mod files;
pub mod freehand;
pub mod fsdirs;
pub mod git_place;
pub mod github;
pub mod guest;
pub mod host;
pub mod http;
mod idle_sleep;
pub mod images;
pub mod install;
pub mod instance;
pub mod keep;
mod kilo;
pub mod ledger;
pub mod lifecycle;
mod limits;
pub mod link_preview;
pub mod marketplace;
pub mod mcp_bridge;
pub mod mcp_chat;
pub mod mcp_machines;
pub mod media;
mod models;
mod native_chats;
pub mod openapi;
pub mod pairing;
pub mod pairing_page;
pub mod plugin_driver;
pub mod plugin_runtime;
pub mod plugins;
pub mod push;
pub mod receipts;
pub mod registry;
pub mod shown;
pub mod shutdown;
pub mod signin;
pub mod siwc;
pub mod skills;
pub mod slash;
pub mod snapshots;
pub mod supervisor;
pub mod sync;
pub mod team;
pub mod teleport_host;
pub mod turn_checks;

pub use app::{AppOptions, serve};
pub use registry::HarnessRegistry;
pub use supervisor::{Supervisor, SupervisorError};
