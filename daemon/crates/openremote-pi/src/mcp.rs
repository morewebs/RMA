//! The chat's MCP servers, handed to Pi through an extension of RMA's own:
//! Pi takes per-run servers only from one, and it asks before no tool call,
//! so the extension does the asking too. It carries the chat's tool hook as
//! well.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use openremote_harness::{DriverError, SpawnOptions};
use serde_json::{Value, json};

const EXTENSION: &str = include_str!("mcp-extension.js");

/// Its name in the chat's data folder. Pi reads a `.ts` file through its own
/// loader wherever it lies, so the extension can ask Pi's package for its
/// version. A `.js` file under a folder whose package.json says
/// `"type": "module"` goes to Node, which knows no such package.
const EXTENSION_FILE: &str = "rma-mcp.ts";

/// Carries the servers to the extension, off the command line.
pub(crate) const SERVERS_ENV: &str = "OPENREMOTE_PI_MCP";

/// The extension file to load and what it reads from [`SERVERS_ENV`]. None
/// with neither servers nor a tool hook, or without a data folder to write
/// the file into.
pub(crate) fn prepare(opts: &SpawnOptions) -> Result<Option<(PathBuf, String)>, DriverError> {
    let Some(dir) = opts.state_dir.as_deref() else {
        return Ok(None);
    };
    if opts.mcp_servers.is_empty() && opts.tool_hook.is_none() {
        return Ok(None);
    }
    let path = dir.join(EXTENSION_FILE);
    if let Err(e) = write_extension(dir, &path, EXTENSION) {
        let why = format!(
            "pi's MCP extension could not be written at {}: {e}",
            path.display()
        );
        if opts.mcp_servers.is_empty() {
            // The chat matters more than the plugins that watch it.
            eprintln!("{why}");
            return Ok(None);
        }
        return Err(DriverError::Spawn(why));
    }
    let servers: Vec<Value> = opts
        .mcp_servers
        .iter()
        .map(|s| json!({"id": s.id, "command": s.command, "args": s.args}))
        .collect();
    let mut setup = json!({"servers": servers, "allowed": opts.allowed_tools});
    if let Some(hook) = &opts.tool_hook {
        setup["hook"] = json!({
            "command": hook.command,
            "args": hook.args,
            "timeout": openremote_harness::ToolHook::TIMEOUT_SECS,
        });
    }
    Ok(Some((path, setup.to_string())))
}

pub(crate) fn write_extension(dir: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    let current = || std::fs::read(path).is_ok_and(|bytes| bytes == text.as_bytes());
    if current() {
        return Ok(());
    }
    openremote_core::fsx::create_private_dir(dir)?;
    match openremote_core::fsx::write_private(path, text.as_bytes()) {
        // Another chat starting at the same moment may have written it.
        Err(_) if current() => Ok(()),
        result => result,
    }
}

/// Whether Pi took the servers, read off its own frames. It says both at
/// session start, before it reads the first call.
#[derive(Default)]
pub(crate) struct Taken {
    on: AtomicBool,
    /// Nothing in Pi connects registered servers.
    refused: AtomicBool,
}

impl Taken {
    pub(crate) fn note(&self, frame: &Value) {
        let field = |name| frame.get(name).and_then(Value::as_str);
        match field("type") {
            Some("extension_ui_request")
                if field("method") == Some("setStatus")
                    && field("statusKey") == Some("rma-mcp") =>
            {
                self.on.store(true, Ordering::Relaxed);
            }
            Some("extension_error") if field("event") == Some("register_mcp_server") => {
                self.refused.store(true, Ordering::Relaxed);
            }
            _ => {}
        }
    }

    pub(crate) fn taken(&self) -> bool {
        self.on.load(Ordering::Relaxed) && !self.refused.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use openremote_harness::McpServer;

    use super::*;

    #[test]
    fn servers_go_to_the_extension_only_when_there_are_some() {
        let dir = tempfile_dir("rma-pi-mcp");
        let mut opts = SpawnOptions {
            state_dir: Some(dir.clone()),
            ..Default::default()
        };
        assert!(
            prepare(&opts).unwrap().is_none(),
            "direct level gives nothing"
        );
        assert!(!dir.join(EXTENSION_FILE).exists());

        opts.mcp_servers = vec![McpServer {
            id: "openremote".into(),
            command: "rma".into(),
            args: vec!["mcp-chat".into()],
        }];
        opts.allowed_tools = vec!["mcp__openremote__read_chat".into()];
        let (path, setup) = prepare(&opts).unwrap().expect("an extension");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), EXTENSION);
        let setup: Value = serde_json::from_str(&setup).unwrap();
        assert_eq!(
            setup,
            json!({
                "servers": [{"id": "openremote", "command": "rma", "args": ["mcp-chat"]}],
                "allowed": ["mcp__openremote__read_chat"],
            })
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_chat_starts_without_the_tool_hook_when_it_cannot_be_written() {
        let file = tempfile_dir("rma-pi-not-a-folder");
        std::fs::write(&file, "").unwrap();
        let mut opts = SpawnOptions {
            state_dir: Some(file.clone()),
            tool_hook: Some(openremote_harness::ToolHook {
                command: "rma".into(),
                args: Vec::new(),
            }),
            ..Default::default()
        };
        assert!(prepare(&opts).unwrap().is_none());
        opts.mcp_servers = vec![McpServer {
            id: "openremote".into(),
            command: "rma".into(),
            args: Vec::new(),
        }];
        assert!(prepare(&opts).is_err(), "the chat's tools are missed");
        let _ = std::fs::remove_file(file);
    }

    fn tempfile_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{name}-{}", std::process::id()))
    }

    #[test]
    fn pi_takes_the_servers_only_when_it_says_so() {
        let status = json!({"type": "extension_ui_request", "method": "setStatus",
                            "statusKey": "rma-mcp", "statusText": "on"});
        let taken = Taken::default();
        assert!(!taken.taken(), "an older Pi says nothing");
        taken.note(&status);
        assert!(taken.taken());
        taken.note(&json!({"type": "extension_error", "event": "register_mcp_server"}));
        assert!(!taken.taken(), "nothing connects them");
    }
}
