//! The chat's tool hook on Codex's command line. Codex runs a hook only once
//! it is trusted by its hash. RMA vouches for its own hook this way and for no
//! other, so a hook the user or a project has not had trusted stays untrusted.

use openremote_harness::ToolHook;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const EVENTS: [(&str, &str); 2] = [
    ("PreToolUse", "pre_tool_use"),
    ("PostToolUse", "post_tool_use"),
];

/// Where Codex says a hook from its command line was read.
const SOURCE: &str = if cfg!(windows) {
    r"C:\<session-flags>\config.toml"
} else {
    "/<session-flags>/config.toml"
};

/// The `-c` words that add the hook and its trust.
pub(crate) fn overrides(hook: &ToolHook) -> Vec<String> {
    // A JSON string is a TOML string too.
    let line = Value::String(hook.shell_line()).to_string();
    let timeout = ToolHook::TIMEOUT_SECS;
    let mut args = Vec::new();
    let mut trust = Vec::new();
    for (event, key) in EVENTS {
        args.push("-c".to_string());
        args.push(format!(
            r#"hooks.{event}=[{{matcher="*",hooks=[{{type="command",command={line},timeout={timeout}}}]}}]"#
        ));
        trust.push(format!(
            r#"'{SOURCE}:{key}:0:0'={{trusted_hash="{}"}}"#,
            hash(key, &hook.shell_line())
        ));
    }
    args.push("-c".to_string());
    args.push(format!("hooks.state={{{}}}", trust.join(",")));
    args
}

/// Codex's own identity of a hook: the SHA-256 of its JSON with sorted keys.
fn hash(event: &str, line: &str) -> String {
    // serde_json keeps an object's keys sorted.
    let identity = json!({
        "event_name": event,
        "hooks": [{
            "async": false,
            "command": line,
            "timeout": ToolHook::TIMEOUT_SECS,
            "type": "command",
        }],
        "matcher": "*",
    });
    let digest = Sha256::digest(identity.to_string().as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_the_one_codex_works_out() {
        // As `hooks/list` of Codex 0.179.0 answered for this hook.
        assert_eq!(
            hash(
                "post_tool_use",
                "node B:/ctxmode-work/probe/h.mjs codex swap post"
            ),
            "sha256:2ea978150121ea5a1b8280889f648bc3bc262dceffac8a0515641c6595641639"
        );
    }

    #[test]
    fn only_the_chats_own_hook_is_trusted() {
        let args = overrides(&ToolHook {
            command: "/opt/rma/openremote-daemon".into(),
            args: vec!["chat-hook".into()],
        });
        assert_eq!(args.len(), 6);
        assert!(args[1].contains(r#"command="/opt/rma/openremote-daemon chat-hook""#));
        assert_eq!(args[5].matches("trusted_hash").count(), EVENTS.len());
    }
}
