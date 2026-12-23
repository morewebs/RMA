//! Print mode, for an agy without a usable `agy acp`: one process per prompt,
//! one conversation across them (the grok print-mode shape with Antigravity's
//! own frames). The first prompt's `init` names the conversation; later
//! prompts respawn with `--conversation <id>`. The turn boundary is the
//! `result` frame with Antigravity's own status word.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openremote_core::TurnOutcome;
use openremote_harness::{
    DriverError, DriverEvent, Image, Prompt, Resolution, SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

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

pub(crate) struct PrintDriver {
    shared: Arc<Shared>,
    session_tx: mpsc::Sender<DriverEvent>,
    resolution: Resolution,
    opts: SpawnOptions,
}

impl PrintDriver {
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
        let program = executable(&self.resolution)?;
        let cwd = self.opts.cwd.clone();
        let conversation = self.shared.conversation.lock().unwrap().clone();
        let args = build_args(&self.opts, conversation.as_deref())?;
        let mut command = Command::new(program);
        command.envs(
            self.opts
                .extra_env
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str())),
        );
        command
            .args(&args)
            .current_dir(&cwd)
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

    /// Show the user a line in the transcript. Meant for a chat that just
    /// started, whose queue still has room.
    pub fn note(&self, text: String) {
        let _ = self.session_tx.try_send(DriverEvent::Note { text });
    }
}

pub(crate) fn executable(resolution: &Resolution) -> Result<PathBuf, DriverError> {
    match resolution {
        Resolution::Executable(path) => Ok(path.clone()),
        Resolution::NodeScript { .. } => Err(DriverError::Spawn(
            "agy does not ship a node-script layout".to_string(),
        )),
        Resolution::Unavailable => Err(DriverError::Spawn("agy CLI not found".to_string())),
    }
}

/// The argv after the executable: every flag, then `--print=` last.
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
            "plan" => push_word(&mut args, "--mode", "plan")?,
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

pub(crate) fn validate_images(images: &[Image]) -> Result<(), DriverError> {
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

/// One prompt's reply as its frames come in.
#[derive(Default)]
struct Reply {
    /// The text already sent as whole messages, as it streamed.
    said: String,
    /// The text streamed since then.
    saying: String,
    /// Tool calls shown and not yet settled.
    open: HashSet<String>,
}

impl Reply {
    fn on_step(&mut self, step: &Value) -> Vec<DriverEvent> {
        let mut events = Vec::new();
        if step["step_type"] == "tool" {
            self.on_tool(step, &mut events);
        }
        if let Some(delta) = step["text_delta"].as_str() {
            self.saying.push_str(delta);
            events.push(DriverEvent::TextDelta {
                text: delta.to_string(),
            });
        }
        events
    }

    /// A tool step is reported once as it starts and once as it ends, under
    /// the same place in the conversation.
    fn on_tool(&mut self, step: &Value, events: &mut Vec<DriverEvent>) {
        let info = &step["tool_info"];
        let (Some(index), Some(name)) = (
            step["step_index"].as_u64(),
            step["tool_name"].as_str().or(info["name"].as_str()),
        ) else {
            return;
        };
        let conversation = step["conversation_id"].as_str().unwrap_or_default();
        let id = format!("{conversation}:{index}");
        let (name, input) = tool(name, &info["parameters"]);
        if self.open.insert(id.clone()) {
            // What was said before the call stays above its card.
            let text = self.saying.trim_end();
            if !text.is_empty() {
                events.push(DriverEvent::AssistantText {
                    text: text.to_string(),
                });
            }
            self.said.push_str(&self.saying);
            self.saying.clear();
            events.push(DriverEvent::ToolStarted {
                tool_use_id: id.clone(),
                name: name.clone(),
                input,
                parent_call_id: None,
            });
        }
        let is_error = match step["state"].as_str() {
            Some("DONE") => false,
            Some("ERROR") => true,
            _ => return,
        };
        self.open.remove(&id);
        let text = if is_error {
            &info["error"]["message"]
        } else {
            &info["output"]
        };
        events.push(DriverEvent::ToolResult {
            tool_use_id: id,
            name,
            text: text.as_str().unwrap_or_default().to_string(),
            is_error,
            images: Vec::new(),
            parent_call_id: None,
        });
    }

    fn on_result(&mut self, result: &Value) -> Vec<DriverEvent> {
        let mut events = Vec::new();
        let status = result["status"].as_str().unwrap_or("FAILURE");
        // The response is the whole reply; a part already sent stays out.
        let response = result["response"].as_str().unwrap_or_default();
        let text = if self.said.is_empty() {
            response
        } else {
            response.strip_prefix(&self.said).unwrap_or(&self.saying)
        };
        let text = text.trim_end_matches('\n');
        if !text.is_empty() {
            events.push(DriverEvent::AssistantText {
                text: text.to_string(),
            });
        }
        // The result frame's usage is the same input usage the Anthropic
        // wire carries.
        if let Some(used) = openremote_harness::anthropic_wire::context_used(result.get("usage")) {
            events.push(DriverEvent::ContextUsed { used, window: None });
        }
        let coarse = if status == "SUCCESS" {
            TurnOutcome::Completed
        } else {
            TurnOutcome::Failed
        };
        events.push(DriverEvent::TurnCompleted {
            subtype: status.to_string(),
            coarse,
            is_error: coarse == TurnOutcome::Failed,
            error_message: result["error"]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_string),
        });
        events
    }
}

/// A tool as the console names it: an MCP call goes by its own tool, not by
/// the one Antigravity wraps them all in.
fn tool(name: &str, parameters: &Value) -> (String, Value) {
    let or_empty = |value: &Value| match value {
        Value::Null => json!({}),
        value => value.clone(),
    };
    if name == "call_mcp_tool" {
        if let (Some(server), Some(tool)) = (
            parameters["ServerName"].as_str(),
            parameters["ToolName"].as_str(),
        ) {
            let input = or_empty(&parameters["Arguments"]);
            return (format!("mcp__{server}__{tool}"), input);
        }
    }
    (name.to_string(), or_empty(parameters))
}

async fn read_prompt(
    mut reader: openremote_harness::LineReader<BufReader<tokio::process::ChildStdout>>,
    tx: mpsc::Sender<DriverEvent>,
    shared: Arc<Shared>,
) {
    let mut saw_result = false;
    let mut reply = Reply::default();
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
                for event in reply.on_step(&frame["step_update"]) {
                    let _ = tx.send(event).await;
                }
            }
            "result" => {
                saw_result = true;
                for event in reply.on_result(&frame["result"]) {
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
    let mut command = Command::new(program);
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

    fn step(index: u64, state: &str, name: &str, info: Value) -> Value {
        json!({
            "conversation_id": "c", "step_index": index, "state": state, "step_type": "tool",
            "tool_name": name, "tool_info": info
        })
    }

    fn said(index: u64, text: &str) -> Value {
        json!({
            "conversation_id": "c", "step_index": index, "state": "DONE",
            "step_type": "agent_response", "text_delta": text
        })
    }

    /// The events in short, without the live deltas.
    fn words(events: &[DriverEvent]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                DriverEvent::TextDelta { .. } => None,
                DriverEvent::AssistantText { text } => Some(format!("says {text}")),
                DriverEvent::ToolStarted {
                    tool_use_id,
                    name,
                    input,
                    ..
                } => Some(format!("start {tool_use_id} {name} {input}")),
                DriverEvent::ToolResult {
                    tool_use_id,
                    name,
                    text,
                    is_error,
                    ..
                } => Some(format!("end {tool_use_id} {name} {is_error} {text}")),
                DriverEvent::TurnCompleted { subtype, .. } => Some(format!("done {subtype}")),
                other => Some(format!("{other:?}")),
            })
            .collect()
    }

    // Frames as agy 1.6.3 printed them.
    #[test]
    fn tool_steps_become_cards_between_the_words_around_them() {
        let read = json!({"name": "read_file", "parameters": {"Path": "a.txt"}});
        let mut missing = read.clone();
        missing["error"] = json!({"type": "TOOL_ERROR", "message": "file does not exist"});
        let mut done = read.clone();
        done["output"] = json!("1 lines, 6 bytes");
        let mut reply = Reply::default();
        let mut events = Vec::new();
        for frame in [
            json!({"conversation_id": "c", "step_index": 0, "state": "DONE", "step_type": "user_input"}),
            said(1, "Now reading.\n"),
            step(2, "ACTIVE", "read_file", read.clone()),
            step(2, "DONE", "read_file", done),
            step(3, "ACTIVE", "read_file", read),
            step(3, "ERROR", "read_file", missing),
            said(4, "all done\n"),
        ] {
            events.extend(reply.on_step(&frame));
        }
        events.extend(reply.on_result(&json!({
            "status": "SUCCESS", "response": "Now reading.\nall done\n"
        })));
        assert_eq!(
            words(&events),
            [
                "says Now reading.",
                r#"start c:2 read_file {"Path":"a.txt"}"#,
                "end c:2 read_file false 1 lines, 6 bytes",
                r#"start c:3 read_file {"Path":"a.txt"}"#,
                "end c:3 read_file true file does not exist",
                "says all done",
                "done SUCCESS",
            ]
        );
    }

    #[test]
    fn a_step_that_only_ends_still_gets_its_card() {
        let call = json!({"parameters": {
            "ServerName": "openremote", "ToolName": "remember", "Arguments": {"text": "hi"}
        }});
        let events = Reply::default().on_step(&step(1, "DONE", "call_mcp_tool", call));
        assert_eq!(
            words(&events),
            [
                r#"start c:1 mcp__openremote__remember {"text":"hi"}"#,
                "end c:1 mcp__openremote__remember false ",
            ]
        );
        // A step without a place or a name has nothing to show.
        let nameless = Reply::default().on_step(&json!({"step_type": "tool"}));
        assert!(nameless.is_empty());
    }

    #[test]
    fn a_response_that_leaves_out_the_first_words_still_ends_the_reply() {
        let mut reply = Reply::default();
        reply.on_step(&said(1, "First.\n"));
        reply.on_step(&step(2, "DONE", "list_dir", json!({})));
        reply.on_step(&said(3, "Last.\n"));
        let events = reply.on_result(&json!({"status": "SUCCESS", "response": "Last.\n"}));
        assert_eq!(words(&events), ["says Last.", "done SUCCESS"]);
    }
}
