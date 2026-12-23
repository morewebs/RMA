//! A chat's own `hooks.json`.
//!
//! Antigravity has no option for hooks, but it reads them from every
//! workspace folder it is given. So each chat gets a folder in RMA's data that
//! holds nothing else, and neither the project nor the user's settings change.

use std::io;
use std::path::{Path, PathBuf};

use openremote_core::fsx::{create_private_dir, write_private};
use openremote_harness::{SpawnOptions, ToolHook};
use serde_json::{Value, json};

/// The tools that write files. Antigravity's `default` mode runs these inside
/// the workspace without asking, and only a hook can make it ask.
const EDITS: &str = "write_file|edit_file";

pub(crate) struct ChatHooks {
    folder: PathBuf,
    tool_hook: Option<ToolHook>,
}

impl ChatHooks {
    /// Write the chat's hooks: the plugins' tool hook, if any, and with `ask`
    /// one that makes every file edit ask first.
    pub fn write(opts: &SpawnOptions, ask: bool) -> io::Result<Self> {
        let hooks = Self {
            folder: folder(opts)?,
            tool_hook: opts.tool_hook.clone(),
        };
        hooks.rewrite(ask)?;
        Ok(hooks)
    }

    /// Antigravity reads the file again before a turn, so this also reaches a
    /// chat that is open but has had no prompt.
    pub fn rewrite(&self, ask: bool) -> io::Result<()> {
        let file = self.file();
        create_private_dir(&self.folder)?;
        create_private_dir(&self.folder.join(".agents"))?;
        make_writable(&file);
        let text = contents(self.tool_hook.as_ref(), ask).to_string();
        write_private(&file, text.as_bytes())?;
        // The folder is part of the agent's workspace, where it may write.
        // Read-only keeps it from editing its own hooks away.
        let mut permissions = std::fs::metadata(&file)?.permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions)
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn has_tool_hook(&self) -> bool {
        self.tool_hook.is_some()
    }

    /// Best effort: a folder left behind is written over by the next start.
    pub fn remove(&self) {
        make_writable(&self.file());
        let _ = std::fs::remove_dir_all(&self.folder);
    }

    fn file(&self) -> PathBuf {
        self.folder.join(".agents").join("hooks.json")
    }
}

/// `<state_dir>/chats/<chat id>`, absolute as ACP wants it.
fn folder(opts: &SpawnOptions) -> io::Result<PathBuf> {
    let missing = |what: &str| io::Error::new(io::ErrorKind::NotFound, what.to_string());
    let state = opts
        .state_dir
        .as_deref()
        .ok_or_else(|| missing("no folder for the App's state"))?;
    let chat = opts
        .extra_env
        .iter()
        .find(|(name, _)| name == "RMA_CHAT_ID")
        .map(|(_, id)| id.as_str())
        .filter(|id| {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        })
        .ok_or_else(|| missing("no chat id to name the folder after"))?;
    std::path::absolute(state.join("chats").join(chat))
}

fn contents(tool_hook: Option<&ToolHook>, ask: bool) -> Value {
    let group = |matcher: &str, command: String| {
        json!([{
            "matcher": matcher,
            "hooks": [{ "type": "command", "command": command, "timeout": ToolHook::TIMEOUT_SECS }]
        }])
    };
    let mut hooks = json!({});
    if let Some(hook) = tool_hook {
        let line = hook.cmd_line();
        hooks["rma"] = json!({
            "PreToolUse": group("*", line.clone()),
            "PostToolUse": group("*", line),
        });
    }
    if ask {
        // `ask` would not do: the App's own rules still answer that one.
        let answer = r#"{"decision":"force_ask","reason":"Manual mode"}"#;
        let command = if cfg!(windows) {
            format!("echo {answer}")
        } else {
            format!("echo '{answer}'")
        };
        hooks["rma-ask"] = json!({ "PreToolUse": group(EDITS, command) });
    }
    hooks
}

/// Windows neither replaces nor deletes a read-only file. Elsewhere the
/// folder's own permissions decide that.
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn make_writable(file: &Path) {
    if let Ok(metadata) = std::fs::metadata(file) {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(false);
        let _ = std::fs::set_permissions(file, permissions);
    }
}

#[cfg(not(windows))]
fn make_writable(_file: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(state: &Path, chat: &str) -> SpawnOptions {
        SpawnOptions {
            state_dir: Some(state.to_path_buf()),
            extra_env: vec![("RMA_CHAT_ID".into(), chat.into())],
            tool_hook: Some(ToolHook {
                command: "/opt/my rma/rma".into(),
                args: vec!["chat-hook".into()],
            }),
            ..Default::default()
        }
    }

    fn read(hooks: &ChatHooks) -> Value {
        serde_json::from_slice(&std::fs::read(hooks.file()).unwrap()).unwrap()
    }

    #[test]
    fn a_chat_gets_a_read_only_file_that_a_later_start_can_replace_and_remove() {
        let state = tempfile::tempdir().unwrap();
        let opts = opts(state.path(), "chat-1");
        let hooks = ChatHooks::write(&opts, true).unwrap();
        assert!(hooks.folder().is_absolute());
        assert!(hooks.folder().ends_with("chats/chat-1"));
        let metadata = std::fs::metadata(hooks.file()).unwrap();
        assert!(metadata.permissions().readonly());

        let written = read(&hooks);
        let line = opts.tool_hook.as_ref().unwrap().cmd_line();
        for event in ["PreToolUse", "PostToolUse"] {
            let group = &written["rma"][event][0];
            assert_eq!(group["matcher"], "*");
            assert_eq!(group["hooks"][0]["command"], line.as_str());
            assert_eq!(group["hooks"][0]["timeout"], ToolHook::TIMEOUT_SECS);
        }
        let ask = &written["rma-ask"]["PreToolUse"][0];
        assert_eq!(ask["matcher"], "write_file|edit_file");
        let command = ask["hooks"][0]["command"].as_str().unwrap();
        assert!(command.contains(r#"{"decision":"force_ask","reason":"Manual mode"}"#));

        let again = ChatHooks::write(&opts, false).unwrap();
        assert!(read(&again).get("rma-ask").is_none());
        again.rewrite(true).unwrap();
        assert!(read(&again).get("rma-ask").is_some());

        again.remove();
        assert!(!again.folder().exists());
    }

    #[test]
    fn without_a_safe_place_nothing_is_written() {
        let state = tempfile::tempdir().unwrap();
        for chat in ["", "..", "../elsewhere", "a/b"] {
            assert!(ChatHooks::write(&opts(state.path(), chat), true).is_err());
        }
        let nowhere = SpawnOptions {
            state_dir: None,
            ..opts(state.path(), "chat-1")
        };
        assert!(ChatHooks::write(&nowhere, true).is_err());
        assert_eq!(std::fs::read_dir(state.path()).unwrap().count(), 0);
    }
}
