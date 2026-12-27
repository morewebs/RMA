//! The chat's tool hook on Muse's command line: `-c hooks.<event>=<JSON>`,
//! which holds for this one process and leaves the person's settings alone.

use openremote_harness::ToolHook;
use serde_json::json;

const EVENTS: [&str; 3] = ["PreToolUse", "PostToolUse", "PostToolUseFailure"];

pub(crate) fn overrides(hook: &ToolHook) -> Vec<String> {
    let line = line(hook, cfg!(windows));
    EVENTS
        .into_iter()
        .flat_map(|event| {
            // Muse skips a handler with a field it does not know.
            let handlers = json!([{
                "matcher": "*",
                "hooks": [{"type": "command", "command": line, "timeout": ToolHook::TIMEOUT_SECS}],
            }]);
            ["-c".to_string(), format!("hooks.{event}={handlers}")]
        })
        .collect()
}

/// The command line for the shell Muse runs a hook in: `cmd.exe` on Windows,
/// `$SHELL -c` elsewhere.
fn line(hook: &ToolHook, windows: bool) -> String {
    if !windows {
        return hook.shell_line();
    }
    hook.plain_line().unwrap_or_else(|| {
        let words: Vec<String> = std::iter::once(&hook.command)
            .chain(&hook.args)
            .map(|word| format!("\"{word}\""))
            .collect();
        // `cmd /C` strips the outer quotes of a line that begins with one.
        format!("call {}", words.join(" "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(command: &str) -> ToolHook {
        ToolHook {
            command: command.into(),
            args: vec!["chat-hook".into()],
        }
    }

    #[test]
    fn each_event_gets_the_hook_as_json() {
        let args = overrides(&hook("/opt/rma/openremote-daemon"));
        assert_eq!(args.len(), 6);
        assert_eq!(args[0], "-c");
        let value = args[1].strip_prefix("hooks.PreToolUse=").unwrap();
        let value: serde_json::Value = serde_json::from_str(value).unwrap();
        assert_eq!(
            value[0]["hooks"][0]["command"],
            "/opt/rma/openremote-daemon chat-hook"
        );
        assert_eq!(value[0]["hooks"][0]["timeout"], ToolHook::TIMEOUT_SECS);
    }

    #[test]
    fn a_windows_path_with_a_space_is_quoted_for_cmd() {
        assert_eq!(
            line(&hook(r"C:\Program Files\RMA\daemon.exe"), true),
            r#"call "C:\Program Files\RMA\daemon.exe" "chat-hook""#
        );
    }
}
