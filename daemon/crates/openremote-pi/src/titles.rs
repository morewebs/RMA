//! A title from a run of Pi beside the chat's: no session, no tools, nothing of
//! the user's loaded. Pi writes no titles by itself.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use openremote_harness::connection::LaunchParts;
use openremote_harness::paths::app_command;
use openremote_harness::titles::{INSTRUCTION, TitleAnswer, request};
use openremote_harness::{AccountLaunch, SpawnOptions};
use tokio::io::AsyncWriteExt;

const TIMEOUT: Duration = Duration::from_secs(45);
const FLAGS: [&str; 12] = [
    "-p",
    "--no-session",
    "--no-tools",
    "--no-extensions",
    "--no-skills",
    "--no-context-files",
    "--no-prompt-templates",
    "--no-mcp",
    "--thinking",
    "off",
    "--system-prompt",
    INSTRUCTION,
];

/// What a run needs to reach the same model as the chat's.
pub(crate) struct TitleRun {
    program: PathBuf,
    prefix: Vec<OsString>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    account: Option<AccountLaunch>,
    connection: LaunchParts,
    pub model: Option<String>,
}

impl TitleRun {
    pub fn new(
        program: PathBuf,
        prefix: Vec<OsString>,
        opts: &SpawnOptions,
        connection: LaunchParts,
    ) -> Self {
        Self {
            program,
            prefix,
            cwd: opts.cwd.clone(),
            env: opts.extra_env.clone(),
            account: opts.account.clone(),
            connection,
            model: opts.model.clone(),
        }
    }

    pub fn write(&self, about: &str) -> TitleAnswer {
        let mut command = app_command(&self.program);
        command.envs(self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        command.env_remove(crate::mcp::SERVERS_ENV);
        command.env_remove(crate::connection::SETUP_ENV);
        self.connection.set_env(&mut command);
        if let Some(account) = &self.account {
            account.apply(&mut command);
        }
        command
            .args(&self.prefix)
            .args(self.account.iter().flat_map(|account| &account.args))
            .args(&self.connection.args)
            .args(FLAGS);
        if let Some(model) = &self.model {
            if openremote_core::validate_argv_word(model).is_ok() {
                command.args(["--model", model.as_str()]);
            }
        }
        command
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());
        let text = request(about);
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let run = async {
                let mut child = command.spawn().map_err(|e| e.to_string())?;
                // Pi reads the message from its input, and starts when that ends.
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes()).await;
                }
                let done = child.wait_with_output().await.map_err(|e| e.to_string())?;
                if done.status.success() {
                    return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
                }
                let said = String::from_utf8_lossy(&done.stderr);
                let said = openremote_harness::without_ansi(&said);
                let last = said.lines().rev().map(str::trim).find(|l| !l.is_empty());
                Err(last.unwrap_or("Pi did not say why").to_string())
            };
            let title = tokio::time::timeout(TIMEOUT, run).await;
            let _ = tx.send(title.unwrap_or_else(|_| Err("Pi took too long".into())));
        });
        rx
    }
}
