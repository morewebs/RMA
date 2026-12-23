use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use crate::{Access, Observer};

/// Where the engine lives and what it knows about its surroundings.
pub struct EngineOptions {
    /// The engine's own folder: command logs, nothing else.
    pub dir: PathBuf,
    /// Folders file tools refuse (the RMA data folder), except [`Self::dir`].
    pub private_dirs: Vec<PathBuf>,
    pub observer: Arc<dyn Observer>,
}

/// What this computer is, as told to agents. Read fresh for each describe.
#[derive(Clone, Debug)]
pub struct Computer {
    pub name: String,
    /// Where commands start and relative paths begin. Exists and is absolute.
    pub start_in: PathBuf,
    /// Folders the user works in, most recent first.
    pub projects: Vec<PathBuf>,
}

/// The answer to `describe`.
#[derive(Clone, Debug, Serialize)]
pub struct Description {
    pub instructions: String,
    pub tools: Vec<Value>,
}

/// One tool call from one agent.
#[derive(Clone, Debug)]
pub struct Call {
    /// Unique per call; a repeat joins the first.
    pub call_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub tool: String,
    pub arguments: Value,
}

/// A command that is running, or finished within the last hour.
#[derive(Clone, Debug, Serialize)]
pub struct TaskView {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub started_at_ms: i64,
    pub running: bool,
    pub exit_code: Option<i32>,
}

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error("the file changed after the agent's edit")]
    ChangedSince,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// The tools. Cheap to clone, shared by every agent.
#[derive(Clone)]
pub struct Engine {
    _private: (),
}

impl Engine {
    /// Must run inside a Tokio runtime. Does no slow work.
    pub fn new(options: EngineOptions) -> Self {
        let _ = options;
        todo!()
    }

    /// The shell commands run in, for the owner's page: "Git Bash", "zsh".
    pub fn shell_name(&self) -> String {
        todo!()
    }

    pub async fn describe(&self, computer: &Computer, access: Access) -> Description {
        let _ = (computer, access);
        todo!()
    }

    /// Runs a call and returns an MCP tool result. Never panics, never takes
    /// longer than about 50 seconds. A tool failure is a result with
    /// `isError: true`.
    pub async fn call(&self, computer: &Computer, access: Access, call: Call) -> Value {
        let _ = (computer, access, call);
        todo!()
    }

    /// Stops a running call, if this agent made it, and the command it runs.
    pub async fn cancel(&self, agent_id: &str, call_id: &str) -> bool {
        let _ = (agent_id, call_id);
        todo!()
    }

    pub fn tasks(&self) -> Vec<TaskView> {
        todo!()
    }

    pub async fn stop_task(&self, task_id: &str) -> bool {
        let _ = task_id;
        todo!()
    }

    /// Stops every task and every running call, and returns when their
    /// processes are gone. New calls are still accepted afterwards.
    pub async fn stop_all(&self) {
        todo!()
    }

    /// Puts a file back to `before` if it still holds `after`, under the same
    /// lock edits take. `before: None` deletes it.
    pub async fn undo(
        &self,
        path: &Path,
        before: Option<&[u8]>,
        after: &[u8],
    ) -> Result<(), UndoError> {
        let _ = (path, before, after);
        todo!()
    }
}
