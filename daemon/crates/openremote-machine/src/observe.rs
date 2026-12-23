use std::path::PathBuf;

use serde_json::Value;

/// Watches calls as they happen, for the owner's activity list and undo.
/// Called inline from the engine: return quickly and never panic.
pub trait Observer: Send + Sync + 'static {
    fn started(&self, start: &CallStart);
    fn ended(&self, end: &CallEnd);
    /// A command that outlived its call has finished or was stopped.
    fn task_ended(&self, task_id: &str, exit_code: Option<i32>, stopped: bool);
    /// Processes a finished command left running have appeared or ended.
    /// Called without any lock held.
    fn tasks_changed(&self) {}
}

#[derive(Clone, Debug)]
pub struct CallStart {
    pub call_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub tool: String,
    /// One line for the owner: the command, or the path.
    pub summary: String,
    pub path: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct CallEnd {
    pub call_id: String,
    pub failed: bool,
    pub stopped: bool,
    pub duration_ms: u64,
    pub exit_code: Option<i32>,
    /// Set when the call returned while its command still runs.
    pub task_id: Option<String>,
    pub change: Option<FileChange>,
    /// The MCP tool result the agent got.
    pub result: Value,
}

/// One file as it was before and after a Write or Edit, as raw bytes.
#[derive(Clone, Debug)]
pub struct FileChange {
    pub path: PathBuf,
    /// `None` when the file did not exist.
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
    pub added: usize,
    pub removed: usize,
}

/// Watches nothing.
pub struct NoObserver;

impl Observer for NoObserver {
    fn started(&self, _: &CallStart) {}
    fn ended(&self, _: &CallEnd) {}
    fn task_ended(&self, _: &str, _: Option<i32>, _: bool) {}
}
