//! Grok over ACP: `grok agent --no-leader [-m <model>] [--plugin-dir <dir>]
//! stdio`, one process for the whole chat. The protocol itself, with what Grok
//! adds to it, is `openremote_acp`'s Grok profile; this is how Grok is
//! started for it.
//!
//! Checked against grok 1.0.77 with a mock model:
//! - The model goes on the command line although ACP can set it: set over ACP,
//!   it loses the user's own `default_reasoning_effort`. A resumed chat ignores
//!   the flag, and the driver then sets the model over ACP.
//! - `--reasoning-effort` loses to that same config key, so the driver sets
//!   the chat's effort over ACP.
//! - After each turn Grok asks the model for a short summary of it, over ACP
//!   and in print mode alike. The user's `features.turn_summary` turns it off.
//! - Once the hooks' folder is gone, a running chat calls its tools without
//!   them, so the folder has to outlive the process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use openremote_acp::Profile;
use openremote_core::fsx;
use openremote_harness::{
    DriverError, DriverEvent, Prompt, Resolution, SessionSettings, SpawnOptions, ToolHook,
};
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::config;
use crate::driver::{push_word, tool_hooks, validate_images};

/// The oldest Grok this was checked with. Older ones run in print mode.
const MIN_VERSION: [u64; 3] = [1, 0, 77];

/// Whether a Grok of this version (`1.0.77`) runs its chats over ACP.
pub fn speaks_acp(version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
    let version: [u64; 3] = std::array::from_fn(|_| parts.next().unwrap_or(0));
    version >= MIN_VERSION
}

/// One Grok chat over ACP.
pub struct AcpDriver {
    inner: openremote_acp::Driver,
    /// The chat's own effort, if it has one.
    effort: Option<String>,
    /// Dropped after `inner` has been shut down.
    hook: Option<HookPlugin>,
}

impl AcpDriver {
    /// Start Grok and open the chat, or load it when `opts` resumes one.
    pub async fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        let mut command = match resolution {
            Resolution::Executable(path) => Command::new(path),
            Resolution::NodeScript { node, script } => {
                let mut command = Command::new(node);
                command.arg(script);
                command
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("grok CLI not found".to_string()));
            }
        };
        let hook = HookPlugin::for_chat(&opts);
        command
            .args(build_args(&opts, hook.as_ref().map(HookPlugin::folder))?)
            .envs(crate::auth::missing_api_keys())
            .current_dir(&opts.cwd);
        let effort = opts.effort.clone();
        let profile = Profile::grok(config::home());
        let (inner, events) =
            openremote_acp::Driver::spawn_with_profile("Grok Build", command, opts, profile)
                .await
                .map_err(|start| start.error)?;
        let driver = Self {
            inner,
            effort,
            hook,
        };
        Ok((driver, events))
    }

    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        validate_images(&prompt.images)?;
        self.inner.send_prompt(prompt).await
    }

    /// Change the model or the effort between turns.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        self.inner.apply_settings(settings).await?;
        if settings.effort.is_some() {
            self.effort = settings.effort.clone();
        } else if settings.model.is_some() {
            // Grok starts a new model on that model's own effort. One that does
            // not offer the chat's keeps it.
            let effort = self.effort.clone().or_else(config::default_effort);
            if effort.is_some() {
                let kept = SessionSettings {
                    effort,
                    ..SessionSettings::default()
                };
                let _ = self.inner.apply_settings(&kept).await;
            }
        }
        Ok(())
    }

    /// The tools that run without a question from now on.
    pub fn set_allowed_tools(&self, tools: Vec<String>) {
        self.inner.set_allowed_tools(tools);
    }

    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        self.inner.interrupt().await
    }

    /// Answer a question. `openremote_acp::answer_outcome` says what the
    /// answer means for the turn.
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        self.inner.answer(harness_ref, choice, request).await
    }

    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        let exit = self.inner.shutdown().await;
        self.hook = None;
        exit
    }
}

/// The argv after the executable. The prompt, the MCP servers, the permission
/// mode and the chat to resume all go over the pipe.
fn build_args(opts: &SpawnOptions, plugin: Option<&Path>) -> Result<Vec<OsString>, DriverError> {
    let mut args: Vec<OsString> = vec!["agent".into(), "--no-leader".into()];
    if let Some(model) = &opts.model {
        push_word(&mut args, "-m", model)?;
    }
    if let Some(folder) = plugin {
        args.extend(["--plugin-dir".into(), folder.as_os_str().to_owned()]);
    }
    args.push("stdio".into());
    Ok(args)
}

/// A Grok plugin that holds only the chat's tool hook, so the user's own agent
/// and hooks stay as they are. The hook names the chat, so each process has a
/// folder of its own, which goes when this is dropped.
struct HookPlugin(PathBuf);

impl HookPlugin {
    fn for_chat(opts: &SpawnOptions) -> Option<Self> {
        let hook = opts.tool_hook.as_ref()?;
        let parent = opts.state_dir.as_ref()?.join("tool-hooks");
        remove_leftovers(&parent);
        Self::write(&parent, hook)
            // The chat matters more than the plugins that watch it.
            .inspect_err(|e| eprintln!("grok's tool hook could not be written: {e}"))
            .ok()
    }

    fn write(parent: &Path, hook: &ToolHook) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let plugin = Self(parent.join(format!("{}{n}", own_prefix())));
        let hooks = plugin.0.join("hooks");
        fsx::create_private_dir(&plugin.0)?;
        fsx::create_private_dir(&hooks)?;
        let manifest = json!({
            "name": "rma-tool-hook",
            "version": "1.0.0",
            "description": "Lets RMA's plugins see this chat's tool calls",
        });
        fsx::write_private(
            &plugin.0.join("plugin.json"),
            manifest.to_string().as_bytes(),
        )?;
        let events = json!({ "hooks": tool_hooks(hook) });
        fsx::write_private(&hooks.join("hooks.json"), events.to_string().as_bytes())?;
        Ok(plugin)
    }

    fn folder(&self) -> &Path {
        &self.0
    }
}

impl Drop for HookPlugin {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn own_prefix() -> String {
    format!("{}-", std::process::id())
}

/// Remove what a daemon that died left behind. The folder belongs to one daemon
/// at a time, and its chats end with it.
fn remove_leftovers(parent: &Path) {
    let own = own_prefix();
    for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        if !entry.file_name().to_string_lossy().starts_with(&own) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook() -> ToolHook {
        ToolHook {
            command: "C:\\Program Files\\RMA\\rma.exe".into(),
            args: vec!["chat-hook".into(), "--session".into(), "s1".into()],
        }
    }

    fn words(args: Vec<OsString>) -> Vec<String> {
        args.into_iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn only_a_version_it_was_checked_with_runs_over_acp() {
        for new in ["1.0.77", "1.0.112", "1.1.0", "2.0.0", "9.9.9"] {
            assert!(speaks_acp(new), "{new}");
        }
        for old in ["1.0.76", "0.9.99", "1.0", "", "unknown"] {
            assert!(!speaks_acp(old), "{old}");
        }
    }

    #[test]
    fn the_command_line_holds_only_what_acp_cannot_say() {
        let opts = SpawnOptions {
            model: Some("grok-4.7".into()),
            effort: Some("high".into()),
            permission_mode: Some("plan".into()),
            resume: Some("chat".into()),
            allowed_tools: vec!["mcp__openremote__read_chat".into()],
            ..SpawnOptions::default()
        };
        assert_eq!(
            words(build_args(&opts, Some(Path::new("hook dir"))).unwrap()),
            [
                "agent",
                "--no-leader",
                "-m",
                "grok-4.7",
                "--plugin-dir",
                "hook dir",
                "stdio"
            ]
        );
        assert_eq!(
            words(build_args(&SpawnOptions::default(), None).unwrap()),
            ["agent", "--no-leader", "stdio"]
        );
    }

    #[test]
    fn a_model_that_reads_as_a_flag_is_refused() {
        let opts = SpawnOptions {
            model: Some("--always-approve".into()),
            ..SpawnOptions::default()
        };
        assert!(build_args(&opts, None).is_err());
    }

    #[test]
    fn the_hook_lives_in_a_plugin_that_goes_with_the_chat() {
        let state = tempfile::tempdir().unwrap();
        let mut opts = SpawnOptions {
            state_dir: Some(state.path().to_path_buf()),
            ..SpawnOptions::default()
        };
        assert!(HookPlugin::for_chat(&opts).is_none(), "no plugin asks");

        opts.tool_hook = Some(hook());
        let first = HookPlugin::for_chat(&opts).expect("a plugin");
        let second = HookPlugin::for_chat(&opts).expect("another");
        assert_ne!(first.folder(), second.folder());

        let read = |file: &str| -> Value {
            let text = std::fs::read_to_string(first.folder().join(file)).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(read("plugin.json")["name"], "rma-tool-hook");
        let hooks = read("hooks/hooks.json");
        for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
            assert_eq!(
                hooks["hooks"][event],
                json!([{ "matcher": "*", "hooks": [{
                    "type": "command",
                    "command": hook().command,
                    "args": hook().args,
                    "timeout": ToolHook::TIMEOUT_SECS,
                }] }]),
                "{event}"
            );
        }

        let folder = first.folder().to_path_buf();
        drop(first);
        assert!(!folder.exists());
        assert!(second.folder().exists());
    }

    #[test]
    fn what_a_dead_daemon_left_is_removed() {
        let state = tempfile::tempdir().unwrap();
        let old = state.path().join("tool-hooks").join("0-1");
        std::fs::create_dir_all(old.join("hooks")).unwrap();
        let opts = SpawnOptions {
            state_dir: Some(state.path().to_path_buf()),
            tool_hook: Some(hook()),
            ..SpawnOptions::default()
        };
        let plugin = HookPlugin::for_chat(&opts).expect("a plugin");
        assert!(!old.exists());
        assert!(plugin.folder().exists());
    }

    #[tokio::test]
    async fn a_missing_grok_is_said() {
        let started = AcpDriver::spawn(&Resolution::Unavailable, SpawnOptions::default()).await;
        assert!(matches!(started, Err(DriverError::Spawn(why)) if why.contains("not found")));
    }
}
