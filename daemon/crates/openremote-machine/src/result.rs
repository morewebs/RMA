use std::path::PathBuf;

use serde_json::{Value, json};

use crate::FileChange;

/// Who is calling and from where, for one tool call.
#[derive(Clone, Debug)]
pub(crate) struct CallCtx {
    pub agent_id: String,
    pub client_id: String,
    /// Relative paths and commands begin here.
    pub start_in: PathBuf,
}

/// What a tool did: the MCP content for the agent, and facts for the owner.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub content: Vec<Value>,
    pub failed: bool,
    pub stopped: bool,
    pub exit_code: Option<i32>,
    pub task_id: Option<String>,
    pub change: Option<FileChange>,
}

impl Outcome {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![json!({ "type": "text", "text": text.into() })],
            ..Self::default()
        }
    }

    /// A failure the agent reads and can act on.
    pub fn fail(text: impl Into<String>) -> Self {
        Self {
            failed: true,
            ..Self::text(text)
        }
    }

    /// A call that was cancelled.
    pub fn stopped(text: impl Into<String>) -> Self {
        Self {
            stopped: true,
            ..Self::fail(text)
        }
    }

    pub fn push_text(&mut self, text: impl Into<String>) {
        self.content
            .push(json!({ "type": "text", "text": text.into() }));
    }

    pub fn to_mcp(&self) -> Value {
        let mut result = json!({ "content": self.content });
        if self.failed {
            result["isError"] = json!(true);
        }
        result
    }
}
