//! A chat's driver, over ACP where the installed agy speaks it well enough
//! and in print mode otherwise.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use openremote_acp::{Profile, StartError, StartFailure};
use openremote_core::model::{
    PERMISSION_AUTO, PERMISSION_BYPASS, PERMISSION_MANUAL, normalize_canonical_permission,
};
use openremote_harness::{
    DriverError, DriverEvent, Prompt, Resolution, SessionSettings, SpawnOptions,
};
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::hooks::ChatHooks;
use crate::print::{PrintDriver, executable, validate_images};

pub use crate::print::models;

const LABEL: &str = "Antigravity";

/// The first agy whose ACP server was checked against this driver: MCP tools,
/// hooks from an extra folder and forms.
const ACP_SINCE: [u64; 3] = [1, 6, 3];

/// Whether an agy of this version (`1.6.3`) runs its chats over ACP.
pub fn acp_supported(version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
    let mut next = || parts.next().flatten();
    match (next(), next(), next()) {
        (Some(major), Some(minor), Some(patch)) => [major, minor, patch] >= ACP_SINCE,
        _ => false,
    }
}

type Started = (Driver, mpsc::Receiver<DriverEvent>);

pub struct Driver {
    mode: Mode,
}

enum Mode {
    Print(Box<PrintDriver>),
    Acp(Box<AcpChat>),
}

struct AcpChat {
    driver: openremote_acp::Driver,
    hooks: Option<ChatHooks>,
}

impl Driver {
    /// A chat in print mode. No process runs until the first prompt.
    pub fn spawn(resolution: &Resolution, opts: SpawnOptions) -> Result<Started, DriverError> {
        let (driver, rx) = PrintDriver::spawn(resolution, opts)?;
        let mode = Mode::Print(Box::new(driver));
        Ok((Self { mode }, rx))
    }

    /// A chat over `agy acp`, for a version [`acp_supported`] accepts. When
    /// that does not start, the chat runs in print mode instead and a note
    /// says why. No prompt has been sent by then, so nothing can run twice.
    pub async fn spawn_acp(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<Started, DriverError> {
        let program = Program::at(executable(resolution)?);
        let why = if program.hung_before() {
            "it did not answer in time earlier"
        } else {
            match start_acp(&program.path, opts.clone()).await {
                Ok(started) => return Ok(started),
                Err(start) => {
                    let Some(why) = fallback_reason(&start.failure) else {
                        return Err(start.error);
                    };
                    eprintln!("antigravity over ACP: {start}");
                    if start.failure == StartFailure::TimedOut {
                        program.remember_hang();
                    }
                    why
                }
            }
        };
        let (driver, rx) = PrintDriver::spawn(resolution, opts)?;
        driver.note(format!("{LABEL} started without RMA's tools: {why}."));
        let mode = Mode::Print(Box::new(driver));
        Ok((Self { mode }, rx))
    }

    /// Whether one ACP process serves the whole chat. In print mode each
    /// prompt starts its own.
    pub fn is_acp(&self) -> bool {
        matches!(self.mode, Mode::Acp(_))
    }

    /// Whether the chat's MCP servers reach the agent.
    pub fn rides_mcp(&self) -> bool {
        self.is_acp()
    }

    /// Whether the chat's tool hook runs. It does not in print mode, nor when
    /// it could not be written.
    pub fn runs_tool_hook(&self) -> bool {
        matches!(&self.mode, Mode::Acp(chat)
            if chat.hooks.as_ref().is_some_and(ChatHooks::has_tool_hook))
    }

    /// Print mode: the permission for the next prompt's process. Over ACP a
    /// chat keeps the one it started with, so a change needs a new start.
    pub fn set_next_permission(&mut self, permission: Option<String>) {
        if let Mode::Print(driver) = &mut self.mode {
            driver.set_next_permission(permission);
        }
    }

    /// Replace the MCP tools that run without asking
    /// (`mcp__<server>__<tool>`). Print mode has no MCP tools.
    pub fn set_allowed_tools(&self, tools: Vec<String>) {
        if let Mode::Acp(chat) = &self.mode {
            chat.driver.set_allowed_tools(tools);
        }
    }

    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        match &mut self.mode {
            Mode::Print(driver) => driver.send_prompt(prompt).await,
            Mode::Acp(chat) => {
                validate_images(&prompt.images)?;
                chat.driver.send_prompt(prompt).await
            }
        }
    }

    /// Change the model of a running chat. Print mode takes it at the start.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        match &mut self.mode {
            Mode::Print(_) => Err(DriverError::Harness(
                "this App applies the model when the chat starts - stop it and resume to change it"
                    .into(),
            )),
            Mode::Acp(chat) => chat.driver.apply_settings(settings).await,
        }
    }

    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        match &mut self.mode {
            Mode::Print(driver) => driver.interrupt().await,
            Mode::Acp(chat) => chat.driver.interrupt().await,
        }
    }

    /// Answer a permission request or a question. Print mode never asks.
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        match &mut self.mode {
            Mode::Print(_) => Err(DriverError::Protocol(
                "antigravity print mode has no remote approval channel".into(),
            )),
            Mode::Acp(chat) => chat.driver.answer(harness_ref, choice, request).await,
        }
    }

    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        match &mut self.mode {
            Mode::Print(driver) => driver.shutdown().await,
            Mode::Acp(chat) => {
                let ended = chat.driver.shutdown().await;
                if let Some(hooks) = &chat.hooks {
                    hooks.remove();
                }
                ended
            }
        }
    }
}

async fn start_acp(program: &Path, opts: SpawnOptions) -> Result<Started, StartError> {
    // Without a word of ours agy starts in its `default` mode, which is Manual.
    let mode = match opts.permission_mode.as_deref() {
        Some(word) => normalize_canonical_permission(word),
        None => Some(PERMISSION_MANUAL),
    };
    let mut manual = mode == Some(PERMISSION_MANUAL);
    // Auto can turn into Manual below, and by then the folders are settled.
    let may_ask = manual || mode == Some(PERMISSION_AUTO);
    let hooks = if may_ask || opts.tool_hook.is_some() {
        // The chat matters more than the plugins that watch it.
        ChatHooks::write(&opts, manual)
            .inspect_err(|e| eprintln!("antigravity's hooks could not be written: {e}"))
            .ok()
    } else {
        None
    };
    let mut asks = manual && hooks.is_some();

    let mut command = Command::new(program);
    command.arg("acp").current_dir(&opts.cwd);
    if mode == Some(PERMISSION_BYPASS) {
        // Its ACP server has no mode for this one.
        command.arg("--dangerously-skip-permissions");
    }
    let folders = hooks.iter().map(|hooks| hooks.folder().to_path_buf());
    let profile = Profile::antigravity(folders.collect());
    let started = openremote_acp::Driver::spawn_with_profile(LABEL, command, opts, profile).await;
    let (driver, mut rx) = match started {
        Ok(started) => started,
        Err(error) => {
            if let Some(hooks) = &hooks {
                hooks.remove();
            }
            return Err(error);
        }
    };

    let mut first = Vec::new();
    if may_ask && !manual {
        // The start has queued the mode the chat is really in.
        while let Ok(event) = rx.try_recv() {
            manual |= matches!(&event, DriverEvent::Initialized { permission_mode: Some(mode), .. }
                if mode == PERMISSION_MANUAL);
            first.push(event);
        }
        asks = manual && hooks.as_ref().is_some_and(|h| h.rewrite(true).is_ok());
    }
    if manual && !asks {
        first.push(DriverEvent::Note {
            text: format!(
                "RMA could not set up Manual mode in full: {LABEL} may edit files in this project without asking."
            ),
        });
    }
    let mode = Mode::Acp(Box::new(AcpChat { driver, hooks }));
    Ok((Driver { mode }, prepend(first, rx)))
}

/// `rx` with `first` ahead of what it still holds.
fn prepend(
    first: Vec<DriverEvent>,
    mut rx: mpsc::Receiver<DriverEvent>,
) -> mpsc::Receiver<DriverEvent> {
    if first.is_empty() {
        return rx;
    }
    let (tx, joined) = mpsc::channel(rx.max_capacity());
    tokio::spawn(async move {
        for event in first {
            if tx.send(event).await.is_err() {
                return;
            }
        }
        while let Some(event) = rx.recv().await {
            if tx.send(event).await.is_err() {
                return;
            }
        }
    });
    joined
}

/// Why print mode takes over after a start over ACP failed, to finish a
/// sentence with. `None` when print mode would only hide the mistake: a model
/// or mode Antigravity does not have.
fn fallback_reason(failure: &StartFailure) -> Option<&'static str> {
    Some(match failure {
        StartFailure::Spawn => "it could not be run",
        StartFailure::Exited => "it stopped while it was starting",
        StartFailure::TimedOut => "it did not answer in time",
        StartFailure::Protocol => "it gave an answer RMA does not understand",
        StartFailure::Rpc { code: -32000, .. } => "it is not signed in on this computer",
        StartFailure::Rpc {
            code: -32002,
            method,
            ..
        } if method == "session/load" => "it did not find this chat",
        StartFailure::Rpc { .. } | StartFailure::Refused => return None,
    })
}

/// An installed agy. An update changes its time, and with it earns another try.
#[derive(Clone, PartialEq)]
struct Program {
    path: PathBuf,
    modified: Option<SystemTime>,
}

/// Programs whose ACP server never answered. Asking each again for every chat
/// would cost a minute a time.
static HUNG: Mutex<Vec<Program>> = Mutex::new(Vec::new());

impl Program {
    fn at(path: PathBuf) -> Self {
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Self { path, modified }
    }

    fn hung_before(&self) -> bool {
        HUNG.lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(self)
    }

    fn remember_hang(self) {
        let mut hung = HUNG.lock().unwrap_or_else(|e| e.into_inner());
        hung.retain(|other| other.path != self.path);
        hung.push(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_version_known_to_work_runs_over_acp() {
        for version in ["1.6.3", "1.6.10", "1.7.0", "2.0.0"] {
            assert!(acp_supported(version), "{version}");
        }
        for version in ["1.6.2", "1.5.30", "0.9.9", "1.6", "", "unknown"] {
            assert!(!acp_supported(version), "{version}");
        }
    }

    #[test]
    fn print_mode_takes_over_only_where_it_can_help() {
        let rpc = |code: i64, method: &str| StartFailure::Rpc {
            method: method.into(),
            code,
            data: Value::Null,
        };
        for failure in [
            StartFailure::Spawn,
            StartFailure::Exited,
            StartFailure::TimedOut,
            StartFailure::Protocol,
            rpc(-32000, "session/new"),
            rpc(-32002, "session/load"),
        ] {
            assert!(fallback_reason(&failure).is_some(), "{failure:?}");
        }
        for failure in [
            StartFailure::Refused,
            rpc(-32602, "session/set_model"),
            rpc(-32602, "session/set_mode"),
            rpc(-32002, "session/set_model"),
        ] {
            assert!(fallback_reason(&failure).is_none(), "{failure:?}");
        }
    }

    #[test]
    fn a_program_that_hung_is_tried_again_once_it_changes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("agy");
        let program = Program::at(path.clone());
        assert!(!program.hung_before());
        program.remember_hang();
        assert!(Program::at(path.clone()).hung_before());
        std::fs::write(&path, "updated").unwrap();
        assert!(!Program::at(path).hung_before());
    }
}
