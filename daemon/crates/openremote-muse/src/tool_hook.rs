//! The chat's tool hook on Muse's command line: `-c hooks.<event>=<JSON>`,
//! which holds for this one process and leaves the person's settings alone.

use openremote_harness::ToolHook;
use serde_json::{Value, json};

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

/// Whether Muse's answer to `hook/list` has a handler for every event the
/// hook needs. Its rows do not name the command, so the person's own handlers
/// for all of the same events would pass for it.
pub(crate) fn installed(list: &Value) -> bool {
    let rows = list["hooks"].as_array();
    EVENTS.iter().all(|event| {
        rows.into_iter().flatten().any(|row| {
            row["enabled"] == true
                && row["handlerKind"] != "plugin"
                && row["event"]
                    .as_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(event))
        })
    })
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
    fn a_hook_muse_left_out_is_noticed() {
        let row = |event: &str, kind: &str, enabled: bool| json!({"event": event, "handlerKind": kind, "enabled": enabled, "key": "k"});
        let before = row("preToolUse", "user", true);
        let after = row("postToolUse", "user", true);
        let failed = |kind, enabled| row("postToolUseFailure", kind, enabled);
        let list = |last: Value| json!({"hooks": [before, after, last]});
        assert!(installed(&list(failed("user", true))));
        assert!(!installed(&list(failed("user", false))));
        assert!(!installed(&list(failed("plugin", true))));
        assert!(!installed(&json!({"hooks": []})));
    }

    #[test]
    fn a_windows_path_with_a_space_is_quoted_for_cmd() {
        assert_eq!(
            line(&hook(r"C:\Program Files\RMA\daemon.exe"), true),
            r#"call "C:\Program Files\RMA\daemon.exe" "chat-hook""#
        );
    }
}
