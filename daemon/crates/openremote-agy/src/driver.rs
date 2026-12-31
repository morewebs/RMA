//! The Antigravity session driver: one process per prompt, one
//! conversation across them (the grok print-mode shape with Antigravity's
//! own frames). The first prompt's `init` names the conversation; later
//! prompts respawn with `--conversation <id>`. The turn boundary is the
//! `result` frame with Antigravity's own status word.

use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openremote_core::TurnOutcome;
use openremote_harness::paths::app_command;
use openremote_harness::{
    DriverError, DriverEvent, Image, Prompt, Resolution, SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use crate::turn::Turn;

/// Maximum pictures accepted per Antigravity prompt (matching composer limits).
const MAX_PROMPT_IMAGES: usize = 10;

/// Base64 length ceiling corresponding to a 5 MiB raw image attachment.
const MAX_IMAGE_BASE64_BYTES: usize = (5 * 1024 * 1024_usize).div_ceil(3) * 4;

/// Why a prompt process ended without a result frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EofReason {
    Completed,
    Interrupted,
    Stopped,
}

struct Shared {
    child: Arc<AsyncMutex<Option<Child>>>,
    reason: StdMutex<EofReason>,
    /// Antigravity's own conversation id, learned from the first init
    /// and updated whenever a respawned process reports one.
    conversation: StdMutex<Option<String>>,
}

pub struct Driver {
    shared: Arc<Shared>,
    session_tx: mpsc::Sender<DriverEvent>,
    resolution: Resolution,
    opts: SpawnOptions,
}

impl Driver {
    /// An agy session starts as pure configuration - no process until
    /// the first prompt. `Initialized` rides the first prompt's init
    /// frame.
    pub fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        if !resolution.is_available() {
            return Err(DriverError::Spawn("agy CLI not found".to_string()));
        }
        let (tx, rx) = mpsc::channel(256);
        Ok((
            Self {
                shared: Arc::new(Shared {
                    child: Arc::new(AsyncMutex::new(None)),
                    reason: StdMutex::new(EofReason::Completed),
                    // A resumed chat continues its own conversation: the
                    // first prompt's process starts on the id the resume
                    // handed over, never on a fresh one.
                    conversation: StdMutex::new(opts.resume.clone()),
                }),
                session_tx: tx,
                resolution: resolution.clone(),
                opts,
            },
            rx,
        ))
    }

    /// Update the permission mode for the next per-prompt process without
    /// tearing down the idle driver shell.
    pub fn set_next_permission(&mut self, permission: Option<String>) {
        self.opts.permission_mode = permission;
    }

    /// Run one prompt as its own agy process.
    ///
    /// The prompt (words and any base64 pictures) enters on stdin as one
    /// NDJSON message and never touches argv: chat text and attachments stay
    /// clear of the CLI's option parser.
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        let frame = prompt_frame(prompt)?;
        let program = match &self.resolution {
            Resolution::Executable(path) => path.clone(),
            Resolution::NodeScript { .. } => {
                return Err(DriverError::Spawn(
                    "agy does not ship a node-script layout".to_string(),
                ));
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("agy CLI not found".to_string()));
            }
        };
        let conversation = self.shared.conversation.lock().unwrap().clone();
        let mut command = prompt_command(&program, &self.opts, conversation.as_deref())?;
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Windows: no console flash, no Ctrl-C from a shared console; the
        // why lives on openremote_harness::creation_flags.
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());

        *self.shared.reason.lock().unwrap() = EofReason::Completed;
        let mut child = command
            .spawn()
            .map_err(|e| DriverError::Spawn(format!("agy: {e}")))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| DriverError::Spawn("stdin not piped".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| DriverError::Spawn("stderr not piped".into()))?;
        {
            let mut guard = self.shared.child.lock().await;
            *guard = Some(child);
        }
        // One message for one prompt, then the pipe closes. Print mode runs a
        // turn per message and ends the run at stdin EOF, so closing the pipe
        // is what tells the CLI this prompt is complete.
        if let Err(e) = stdin.write_all(frame.as_bytes()).await {
            return Err(DriverError::Spawn(format!("agy stdin: {e}")));
        }
        drop(stdin);
        tokio::spawn(read_prompt(
            openremote_harness::LineReader::new(BufReader::new(stdout)),
            self.session_tx.clone(),
            Arc::clone(&self.shared),
        ));
        tokio::spawn(drain_stderr(
            openremote_harness::LineReader::new(BufReader::new(stderr)),
            self.session_tx.clone(),
        ));
        Ok(())
    }

    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        *self.shared.reason.lock().unwrap() = EofReason::Interrupted;
        let mut guard = self.shared.child.lock().await;
        if let Some(child) = guard.as_mut() {
            kill_tree(child).await;
        }
        Ok(())
    }

    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        *self.shared.reason.lock().unwrap() = EofReason::Stopped;
        let mut guard = self.shared.child.lock().await;
        if let Some(mut child) = guard.take() {
            kill_tree(&mut child).await;
            match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
                Ok(Ok(status)) => Ok(status.code()),
                _ => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    /// Antigravity's permission prompts (its `ask_permission` tool) have
    /// no verified remote channel in print mode - nothing ever asks, so
    /// this is never called. Its own `--mode` words govern execution.
    pub async fn answer(
        &mut self,
        _harness_ref: &str,
        _choice: &str,
        _request: &Value,
    ) -> Result<(), DriverError> {
        Err(DriverError::Protocol(
            "antigravity print mode has no remote approval channel".into(),
        ))
    }
}

/// The process of one prompt. Each of them is started on the chat's added
/// account, when it has one, and on nothing else.
fn prompt_command(
    program: &std::path::Path,
    opts: &SpawnOptions,
    conversation: Option<&str>,
) -> Result<Command, DriverError> {
    let mut command = app_command(program);
    command
        .args(opts.account.iter().flat_map(|account| &account.args))
        .args(build_args(opts, conversation)?)
        .current_dir(&opts.cwd)
        .envs(opts.extra_env.iter().map(|(name, value)| (name, value)));
    if let Some(account) = &opts.account {
        account.apply(&mut command);
    }
    Ok(command)
}

/// The argv after the executable, and after what an added account puts first:
/// every flag, then `--print=` last.
///
/// Print mode reads its prompt from stdin when `--print` carries none of its
/// own: `--input-format stream-json` reads one NDJSON message per line and runs
/// a turn per message. That is what keeps chat text out of argv. The form is
/// the CLI's own: an inline empty value turns print mode on without asking for
/// a prompt, and a `--print <word>` followed by more flags is refused rather
/// than guessed at (agy 1.4.7).
fn build_args(
    opts: &SpawnOptions,
    conversation: Option<&str>,
) -> Result<Vec<std::ffi::OsString>, DriverError> {
    let mut args: Vec<std::ffi::OsString> = vec![
        "--output-format".into(),
        "stream-json".into(),
        "--input-format".into(),
        "stream-json".into(),
    ];
    if let Some(model) = &opts.model {
        push_word(&mut args, "--model", model)?;
    }
    if let Some(mode) = &opts.permission_mode {
        // Translate OpenRemote's canonical permission modes into Antigravity's
        // CLI flags while still accepting native mode words verbatim.
        match mode.as_str() {
            "manual" | "default" => {}
            "accept_edits" | "acceptEdits" | "accept-edits" => {
                push_word(&mut args, "--mode", "accept-edits")?;
            }
            word if word == "plan" || openremote_core::model::plan_base(word).is_some() => {
                push_word(&mut args, "--mode", "plan")?;
            }
            "auto" => push_word(&mut args, "--mode", "auto")?,
            "bypass_permissions" | "bypassPermissions" => {
                args.push("--dangerously-skip-permissions".into());
            }
            other => push_word(&mut args, "--mode", other)?,
        }
    }
    if let Some(conversation) = conversation {
        push_word(&mut args, "--conversation", conversation)?;
    }
    args.push("--print=".into());
    Ok(args)
}

/// The one line that carries a prompt and any attached pictures.
///
/// Antigravity's stream input names each message `event`, and a user turn is a
/// `user` event holding an Anthropic-shaped message body whose `content` array
/// carries `text` and base64 `image` blocks.
fn prompt_frame(prompt: &Prompt) -> Result<String, DriverError> {
    validate_images(&prompt.images)?;
    let mut content = Vec::with_capacity(prompt.images.len() + 1);
    if !prompt.text.is_empty() || prompt.images.is_empty() {
        content.push(json!({"type": "text", "text": prompt.text}));
    }
    for image in &prompt.images {
        content.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": image.mime,
                "data": image.data,
            }
        }));
    }
    let mut frame = json!({
        "event": "user",
        "message": {
            "role": "user",
            "content": content,
        },
    })
    .to_string();
    frame.push('\n');
    Ok(frame)
}

fn validate_images(images: &[Image]) -> Result<(), DriverError> {
    if images.len() > MAX_PROMPT_IMAGES {
        return Err(DriverError::Harness(format!(
            "Antigravity accepts at most {MAX_PROMPT_IMAGES} pictures per message"
        )));
    }
    for (idx, image) in images.iter().enumerate() {
        let n = idx + 1;
        if !matches!(
            image.mime.as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        ) {
            return Err(DriverError::Harness(format!(
                "Antigravity attachment {n} has unsupported media type '{}' - only PNG, JPEG, GIF, and WebP pictures are accepted",
                image.mime
            )));
        }
        if !is_valid_base64(&image.data) {
            return Err(DriverError::Harness(format!(
                "Antigravity picture {n} does not carry valid base64 data"
            )));
        }
        if image.data.len() > MAX_IMAGE_BASE64_BYTES {
            return Err(DriverError::Harness(format!(
                "Antigravity picture {n} exceeds the 5 MB attachment limit"
            )));
        }
    }
    Ok(())
}

fn is_valid_base64(data: &str) -> bool {
    let trimmed = data.trim_end_matches('=');
    let pad = data.len() - trimmed.len();
    !trimmed.is_empty()
        && pad <= 2
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
}

/// One flag and its value, refused when the value could be read as grammar
/// instead of as a name.
fn push_word(
    args: &mut Vec<std::ffi::OsString>,
    flag: &str,
    value: &str,
) -> Result<(), DriverError> {
    openremote_core::validate_argv_word(value)
        .map_err(|why| DriverError::Spawn(format!("{flag} {value:?}: {why}")))?;
    args.push(flag.into());
    args.push(value.into());
    Ok(())
}

async fn read_prompt(
    mut reader: openremote_harness::LineReader<BufReader<tokio::process::ChildStdout>>,
    tx: mpsc::Sender<DriverEvent>,
    shared: Arc<Shared>,
) {
    let mut saw_result = false;
    let mut turn = Turn::new(format!("agy-{}", openremote_core::now_ms()));
    loop {
        // Bounded, lossy reads: an over-long line is
        // dropped and invalid UTF-8 decodes lossily, never a fatal break.
        let line = match reader.next_line().await {
            Ok(None) | Err(_) => break,
            Ok(Some(line)) => line,
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(frame) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let event = frame
            .get("event")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match event {
            "init" => {
                let Some(conversation) = frame.get("conversation_id").and_then(Value::as_str)
                else {
                    continue;
                };
                let first = shared.conversation.lock().unwrap().is_none();
                *shared.conversation.lock().unwrap() = Some(conversation.to_string());
                if first {
                    let _ = tx
                        .send(DriverEvent::Initialized {
                            session_ref: conversation.to_string(),
                            model: None,
                            permission_mode: None,
                        })
                        .await;
                }
            }
            "step_update" => {
                for event in frame
                    .get("step_update")
                    .map(|step| turn.step(step))
                    .unwrap_or_default()
                {
                    let _ = tx.send(event).await;
                }
            }
            "result" => {
                saw_result = true;
                let result = frame.get("result").unwrap_or(&Value::Null);
                for event in turn.result(result) {
                    let _ = tx.send(event).await;
                }
            }
            _ => {}
        }
    }
    // EOF semantics: the reason decides what the silence meant.
    if !saw_result {
        let reason = *shared.reason.lock().unwrap();
        match reason {
            EofReason::Interrupted => {
                let _ = tx
                    .send(DriverEvent::TurnCompleted {
                        subtype: "INTERRUPTED".into(),
                        coarse: TurnOutcome::Interrupted,
                        is_error: false,
                        error_message: None,
                    })
                    .await;
            }
            EofReason::Stopped => {
                let _ = tx.send(DriverEvent::StdoutClosed).await;
            }
            EofReason::Completed => {
                let _ = tx
                    .send(DriverEvent::TurnCompleted {
                        subtype: "FAILURE".into(),
                        coarse: TurnOutcome::Failed,
                        is_error: true,
                        error_message: Some(
                            "antigravity exited before the turn finished".to_string(),
                        ),
                    })
                    .await;
            }
        }
    }
}

async fn drain_stderr(
    mut reader: openremote_harness::LineReader<BufReader<tokio::process::ChildStderr>>,
    tx: mpsc::Sender<DriverEvent>,
) {
    loop {
        let line = match reader.next_line().await {
            Ok(None) | Err(_) => break,
            Ok(Some(line)) => line,
        };
        if line.is_empty() {
            continue;
        }
        if tx.send(DriverEvent::Stderr { line }).await.is_err() {
            return;
        }
    }
}

/// The model catalog (`agy models`): one `id<TAB>name` line per model,
/// Antigravity's own words. Backs the console's model slot.
pub async fn models(
    resolution: &Resolution,
) -> Result<Vec<openremote_harness::ModelDescriptor>, DriverError> {
    let program = match resolution {
        Resolution::Executable(path) => path.clone(),
        _ => return Err(DriverError::Spawn("agy CLI not found".to_string())),
    };
    let mut command = app_command(program);
    command
        .arg("models")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Windows: no console flash, no Ctrl-C from a shared console; the
    // why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("agy models: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
    // The catalog must land inside this window. A CLI that hangs or dies
    // mid-print is a failed probe, never an advertisement of nothing: an
    // empty catalog reads as "no models" end to end, and the console
    // would hold it as the harness's own answer.
    let read = tokio::time::timeout(Duration::from_secs(30), async {
        let mut out = String::new();
        let mut reader = BufReader::new(stdout);
        tokio::io::AsyncReadExt::read_to_string(&mut reader, &mut out).await?;
        Ok::<_, std::io::Error>(out)
    });
    let output = match read.await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            kill_tree(&mut child).await;
            return Err(DriverError::Spawn(format!("agy models: {e}")));
        }
        Err(_) => {
            kill_tree(&mut child).await;
            return Err(DriverError::Spawn(
                "agy models: the CLI never finished printing its catalog".into(),
            ));
        }
    };
    // The CLI's own exit is the not-signed-in / broken-install signal: a
    // nonzero exit never vouched for this catalog - a failed probe, not
    // an advertisement of nothing. Output ends at EOF, so the natural
    // exit lands shortly after; a CLI that lingers past this short grace
    // is a hung probe - killed and reported, never answered from.
    let status = match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(e)) => return Err(DriverError::Spawn(format!("agy models: {e}"))),
        Err(_) => {
            kill_tree(&mut child).await;
            return Err(DriverError::Spawn(
                "agy models: the CLI never exited".into(),
            ));
        }
    };
    if !status.success() {
        return Err(DriverError::Spawn(format!(
            "agy models: exited with {}",
            status.code().unwrap_or(-1)
        )));
    }
    let mut models = Vec::new();
    for line in output.lines() {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            continue;
        }
        let (id, name) = match line.split_once('\t') {
            Some((id, name)) => (id, name),
            None => (line, ""),
        };
        models.push(openremote_harness::ModelDescriptor {
            model: id.to_string(),
            display_name: (!name.is_empty()).then(|| name.to_string()),
            resolved_model: None,
            reasoning_efforts: Vec::new(),
            is_default: false,
            // Antigravity's list carries names only: no cost line, no notice.
            detail: None,
            note: None,
        });
    }
    Ok(models)
}

/// Account quota usage (`agy usage --json`), matching `agy -p "/usage"`
/// without starting a conversation or spending quota.
///
/// When `account` is set, the probe runs on that added account's isolated
/// home and stripped env so it never falls back to the machine's default login.
pub async fn usage(
    resolution: &Resolution,
    account: Option<&openremote_harness::AccountLaunch>,
) -> Option<Value> {
    let program = match resolution {
        Resolution::Executable(path) => path.clone(),
        _ => return None,
    };
    let mut command = usage_command(&program, account);
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let read = tokio::time::timeout(Duration::from_secs(12), async {
        let mut out = String::new();
        let mut reader = BufReader::new(stdout);
        tokio::io::AsyncReadExt::read_to_string(&mut reader, &mut out).await?;
        Ok::<_, std::io::Error>(out)
    });
    let output = match read.await {
        Ok(Ok(out)) => out,
        _ => {
            kill_tree(&mut child).await;
            return None;
        }
    };
    let status = match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(Ok(status)) => status,
        _ => {
            kill_tree(&mut child).await;
            return None;
        }
    };
    if !status.success() {
        return None;
    }
    serde_json::from_str::<Value>(&output).ok()
}

fn usage_command(
    program: &std::path::Path,
    account: Option<&openremote_harness::AccountLaunch>,
) -> Command {
    let mut command = app_command(program);
    if let Some(account) = account {
        command.args(&account.args);
    }
    command
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(account) = account {
        account.apply(&mut command);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(model: Option<&str>, mode: Option<&str>) -> SpawnOptions {
        SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            model: model.map(str::to_string),
            permission_mode: mode.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn the_prompt_rides_stdin_and_never_appears_in_argv() {
        let exploit = "--dangerously-skip-permissions fix the build";
        let args = build_args(&opts(Some("gemini-3-pro"), Some("auto")), None).expect("args build");
        let words: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        // Print mode is on, and it carries no prompt of its own.
        assert!(words.iter().any(|word| word == "--print="), "{words:?}");
        // Nothing a chat typed is in there, neither as a word nor inside one.
        for word in &words {
            assert!(!word.contains("--dangerously-skip-permissions"), "{word}");
            assert!(!word.contains("fix the build"), "{word}");
        }

        // The prompt itself is one JSON line on stdin.
        let frame = prompt_frame(&Prompt::text(exploit)).expect("valid prompt");
        assert_eq!(
            frame.matches('\n').count(),
            1,
            "one newline-terminated line"
        );
        let value: Value = serde_json::from_str(frame.trim_end()).expect("the frame is JSON");
        assert_eq!(value["event"], "user");
        assert_eq!(value["message"]["role"], "user");
        assert_eq!(value["message"]["content"][0]["type"], "text");
        assert_eq!(value["message"]["content"][0]["text"], exploit);
    }

    #[test]
    fn image_prompts_encode_base64_blocks_and_refuse_invalid_attachments() {
        let prompt = Prompt {
            text: "check layout".into(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "iVBORw0KGgo=".into(),
                path: None,
            }],
        };
        let frame = prompt_frame(&prompt).expect("valid image frame");
        assert_eq!(frame.matches('\n').count(), 1);
        let value: Value = serde_json::from_str(frame.trim_end()).unwrap();
        assert_eq!(value["message"]["content"][0]["text"], "check layout");
        assert_eq!(
            value["message"]["content"][1],
            json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": "iVBORw0KGgo="
                }
            })
        );

        let image_only = Prompt {
            text: String::new(),
            images: vec![Image {
                mime: "image/jpeg".into(),
                data: "/9j/4AAQ".into(),
                path: None,
            }],
        };
        let frame = prompt_frame(&image_only).expect("image-only frame");
        let value: Value = serde_json::from_str(frame.trim_end()).unwrap();
        assert_eq!(value["message"]["content"].as_array().unwrap().len(), 1);
        assert_eq!(value["message"]["content"][0]["type"], "image");

        // Unsupported MIME and oversized attachments fail honestly.
        let bad_mime = Prompt {
            text: "hi".into(),
            images: vec![Image {
                mime: "application/pdf".into(),
                data: "JVBERi0=".into(),
                path: None,
            }],
        };
        assert!(prompt_frame(&bad_mime).is_err());

        let too_big = Prompt {
            text: "hi".into(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "A".repeat(MAX_IMAGE_BASE64_BYTES + 4),
                path: None,
            }],
        };
        assert!(prompt_frame(&too_big).is_err());

        let bad_b64 = Prompt {
            text: "hi".into(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "not!valid@base64".into(),
                path: None,
            }],
        };
        assert!(prompt_frame(&bad_b64).is_err());
    }

    #[test]
    fn every_prompt_starts_on_the_added_account_and_on_no_key() {
        let mut opts = opts(None, None);
        opts.extra_env = vec![("GEMINI_API_KEY".into(), "made-up".into())];
        let start = |opts: &SpawnOptions| {
            let program = std::path::Path::new("agy");
            let command = prompt_command(program, opts, Some("earlier")).expect("a command");
            let command = command.as_std();
            let first = command.get_args().next().unwrap().to_owned();
            let key = command
                .get_envs()
                .find(|(name, _)| *name == "GEMINI_API_KEY")
                .map(|(_, value)| value.is_some());
            (first, key)
        };
        assert_eq!(start(&opts), ("--output-format".into(), Some(true)));
        opts.account = Some(openremote_harness::AccountLaunch {
            args: vec!["--gemini_dir=/accounts/one".into()],
            remove_env: vec!["GEMINI_API_KEY".into()],
            ..Default::default()
        });
        assert_eq!(
            start(&opts),
            ("--gemini_dir=/accounts/one".into(), Some(false))
        );
    }

    #[test]
    fn a_dash_leading_word_is_refused_before_it_reaches_argv() {
        assert!(build_args(&opts(Some("--dangerously-skip-permissions"), None), None).is_err());
        assert!(build_args(&opts(None, Some("-x")), None).is_err());
        assert!(build_args(&opts(None, None), Some("--dangerously-skip-permissions")).is_err());
    }

    #[test]
    fn canonical_permission_modes_translate_to_agy_flags() {
        let words_for = |mode: &str| -> Vec<String> {
            build_args(&opts(None, Some(mode)), None)
                .expect("args build")
                .into_iter()
                .map(|w| w.to_string_lossy().into_owned())
                .collect()
        };
        let manual = words_for("manual");
        assert!(!manual.iter().any(|w| w == "--mode"));
        assert!(!manual.iter().any(|w| w == "--dangerously-skip-permissions"));

        for (canonical, expected_mode) in [
            ("accept_edits", "accept-edits"),
            ("plan", "plan"),
            ("auto", "auto"),
        ] {
            let words = words_for(canonical);
            let pos = words.iter().position(|w| w == "--mode").expect("--mode");
            assert_eq!(words[pos + 1], expected_mode, "{canonical} -> {words:?}");
        }

        let bypass = words_for("bypass_permissions");
        assert!(bypass.iter().any(|w| w == "--dangerously-skip-permissions"));
        assert!(!bypass.iter().any(|w| w == "--mode"));
    }

    #[test]
    fn usage_command_runs_on_the_added_account_with_json_flag() {
        let program = std::path::Path::new("agy");
        let default_cmd = usage_command(program, None);
        let default_args: Vec<_> = default_cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(default_args, ["usage", "--json"]);

        let account = openremote_harness::AccountLaunch {
            args: vec!["--gemini_dir=/accounts/one".into(), "--no-server".into()],
            remove_env: vec!["GEMINI_API_KEY".into()],
            ..Default::default()
        };
        let scoped_cmd = usage_command(program, Some(&account));
        let scoped_args: Vec<_> = scoped_cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            scoped_args,
            [
                "--gemini_dir=/accounts/one",
                "--no-server",
                "usage",
                "--json"
            ]
        );
    }
}
