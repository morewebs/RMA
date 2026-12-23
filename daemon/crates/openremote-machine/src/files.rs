use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::result::{CallCtx, Outcome};
use crate::{Access, UndoError};

/// OpenProject, Read, Glob, Grep, Write and Edit, with what each agent has
/// read and one lock per file. Cheap to clone.
#[derive(Clone)]
pub(crate) struct FileTools {
    _private: (),
}

impl FileTools {
    /// `allowed` is the engine's own folder, readable inside `private_dirs`.
    pub fn new(private_dirs: Vec<PathBuf>, allowed: PathBuf) -> Self {
        let _ = (private_dirs, allowed);
        todo!()
    }

    /// Whether this module has a tool of that name (exact, case-sensitive).
    pub fn has(tool: &str) -> bool {
        let _ = tool;
        todo!()
    }

    /// MCP listings for the file tools this level allows, in catalog order.
    pub fn listings(start_in: &Path, access: Access) -> Vec<Value> {
        let _ = (start_in, access);
        todo!()
    }

    /// The path a call is about, for the owner's list. Never fails.
    pub fn summary(tool: &str, args: &Value, start_in: &Path) -> (String, Option<PathBuf>) {
        let _ = (tool, args, start_in);
        todo!()
    }

    pub async fn run(&self, ctx: &CallCtx, tool: &str, args: &Value) -> Outcome {
        let _ = (ctx, tool, args);
        todo!()
    }

    /// Project rules this agent has not been shown for the project that holds
    /// `folder`, once every 30 minutes; for commands run there.
    pub async fn rules_for(&self, agent_id: &str, folder: &Path) -> Option<String> {
        let _ = (agent_id, folder);
        todo!()
    }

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
