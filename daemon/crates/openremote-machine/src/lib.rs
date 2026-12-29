//! File and shell tools that let an agent work on this computer.
//!
//! The engine knows nothing about how a call arrives: the RMA daemon feeds it
//! calls from the hosted Machine MCP link, and `examples/stdio.rs` feeds it
//! calls from a local MCP client for evals. It owns the tool catalog, what
//! each access level allows, running commands, and what each agent has read.
//!
//! Text an agent reads (tool descriptions, results, errors) says only what
//! helps it do the work.

mod access;
mod args;
mod catalog;
mod engine;
mod files;
pub mod git;
mod observe;
mod output;
mod paths;
pub mod ports;
mod project;
mod result;
mod shell;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod terminal;

pub use access::Access;
pub use engine::{
    Admission, Call, Computer, Description, Engine, EngineOptions, TaskView, UndoError,
};
pub use files::manage;
pub use observe::{CallEnd, CallStart, FileChange, NoObserver, Observer};
pub use shell::system::isolates_processes;
pub use shell::user_path;
