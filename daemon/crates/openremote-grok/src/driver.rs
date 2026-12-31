//! The Grok session driver: one process per prompt, one conversation
//! across them. The first prompt's `system/init` names the conversation
//! (grok's own session id); later prompts respawn with `--resume <id>`.
//!
//! EOF without a `result` frame means the process died mid-turn: an
//! interrupt maps to `interrupted`, a stop to `StdoutClosed`, anything
//! else to a failed turn with the reason - never silence.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openremote_core::TurnOutcome;
use openremote_harness::anthropic_wire as wire;
use openremote_harness::paths::app_command;
use openremote_harness::{
    DriverError, DriverEvent, Image, Prompt, Resolution, SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use crate::config::{self, DefaultAgent};

/// Maximum pictures accepted per Grok prompt (matching the daemon's composer cap).
const MAX_PROMPT_IMAGES: usize = 10;

/// Base64 length ceiling corresponding to a 5 MiB raw image attachment.
const MAX_IMAGE_BASE64_BYTES: usize = (5 * 1024 * 1024_usize).div_ceil(3) * 4;

/// Why a prompt process ended without a result frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EofReason {
    /// A result frame already ended the turn.
    Completed,
    /// interrupt() killed the process.
    Interrupted,
    /// shutdown() killed the process - the session ends.
    Stopped,
}

struct Shared {
    child: Arc<AsyncMutex<Option<Child>>>,
    reason: StdMutex<EofReason>,
    /// Grok's own conversation id, learned from the first prompt's init
    /// and updated whenever a respawned process reports one - later
    /// prompts resume it.
    session_ref: StdMutex<Option<String>>,
}

pub struct Driver {
    shared: Arc<Shared>,
    session_tx: mpsc::Sender<DriverEvent>,
    resolution: Resolution,
    opts: SpawnOptions,
}

impl Driver {
    /// The next print process takes this word on argv. A process already
    /// running keeps the word it started with.
    pub fn set_next_permission(&mut self, permission_mode: Option<String>) {
        self.opts.permission_mode = permission_mode;
    }

    /// The next print process runs this hook around its tool calls.
    pub fn set_tool_hook(&mut self, hook: Option<openremote_harness::ToolHook>) {
        self.opts.tool_hook = hook;
    }

    /// The next print process runs these tools without a question.
    pub fn set_allowed_tools(&mut self, tools: Vec<String>) {
        self.opts.allowed_tools = tools;
    }

    /// Whether the chat's MCP servers reach the agent: Grok takes them only
    /// from the agent file RMA writes.
    pub fn rides_mcp(&self) -> bool {
        !self.opts.mcp_servers.is_empty() && agent_definition(&self.opts).is_some()
    }

    /// A grok session starts as pure configuration - no process until
    /// the first prompt. `Initialized` rides the first prompt's init
    /// frame, so a fresh session honestly shows `starting` until then.
    pub fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        if !resolution.is_available() {
            return Err(DriverError::Spawn("grok CLI not found".to_string()));
        }
        if opts.endpoint.is_some() {
            return Err(DriverError::Harness(
                "custom endpoints are not available for this harness yet".to_string(),
            ));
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
                    session_ref: StdMutex::new(opts.resume.clone()),
                }),
                session_tx: tx,
                resolution: resolution.clone(),
                opts,
            },
            rx,
        ))
    }

    /// Run one prompt as its own grok process; the reader maps the
    /// Anthropic-wire frames onto driver events.
    ///
    /// Plain-text prompts ride `--prompt-file <path>`; prompts with pictures
    /// serialize Anthropic-style content blocks into a fresh `0600` JSON file
    /// and pass `--prompt-json --prompt-file <path>` so neither text nor
    /// base64 image data ever appears in argv.
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        let (program, prefix): (PathBuf, Vec<std::ffi::OsString>) = match &self.resolution {
            Resolution::Executable(path) => (path.clone(), Vec::new()),
            Resolution::NodeScript { node, script } => {
                (node.clone(), vec![script.as_os_str().to_os_string()])
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("grok CLI not found".to_string()));
            }
        };

        let (payload, is_json) = encode_prompt_payload(prompt)?;
        let cwd = self.opts.cwd.clone();
        let resume = self.shared.session_ref.lock().unwrap().clone();
        // The file is claimed first because the argv has to name it; a word
        // the guard refuses removes it again, so a refusal still leaves
        // nothing behind.
        let prompt_file = write_prompt_fresh(&payload, is_json)?;
        let args = build_args(&self.opts, resume.as_deref(), &prompt_file, is_json);
        let mut args = match args {
            Ok(args) => args,
            Err(e) => {
                let _ = std::fs::remove_file(&prompt_file);
                return Err(e);
            }
        };
        if let Some(definition) = agent_definition(&self.opts) {
            let file = agent_file(&prompt_file);
            // Without it the turn still runs, only without the plugins' hook.
            if write_prompt(&file, &definition).is_ok() {
                args.extend(agent_args(&file, &self.opts.allowed_tools));
            }
        }
        let mut command = app_command(program);
        command
            .args(&prefix)
            .args(self.opts.account.iter().flat_map(|account| &account.args))
            .args(&args)
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        set_environment(&mut command, &self.opts, crate::auth::missing_api_keys);
        // Windows: no console flash, no Ctrl-C from a shared console; the
        // why lives on openremote_harness::creation_flags.
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());

        *self.shared.reason.lock().unwrap() = EofReason::Completed;
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                remove_turn_files(&prompt_file);
                return Err(DriverError::Spawn(format!("grok: {e}")));
            }
        };
        let stdout = match child.stdout.take() {
            Some(stdout) => stdout,
            None => {
                remove_turn_files(&prompt_file);
                return Err(DriverError::Spawn("stdout not piped".into()));
            }
        };
        let stderr = match child.stderr.take() {
            Some(stderr) => stderr,
            None => {
                remove_turn_files(&prompt_file);
                return Err(DriverError::Spawn("stderr not piped".into()));
            }
        };
        {
            let mut guard = self.shared.child.lock().await;
            *guard = Some(child);
        }

        tokio::spawn(read_prompt(
            openremote_harness::LineReader::new(BufReader::new(stdout)),
            self.session_tx.clone(),
            Arc::clone(&self.shared),
            prompt_file,
            self.opts
                .account_home()
                .map(std::path::Path::to_path_buf)
                .or_else(config::home),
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

    /// Stop the session: kill any running prompt. The stopped reason
    /// rides the reader's EOF as `StdoutClosed`.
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

    /// Grok print mode has no remote approval channel (its own
    /// `--permission-mode` words govern) - this is never called because
    /// no `ApprovalRequested` ever fires.
    pub async fn answer(
        &mut self,
        _harness_ref: &str,
        _choice: &str,
        _request: &Value,
    ) -> Result<(), DriverError> {
        Err(DriverError::Protocol(
            "grok print mode has no remote approval channel".into(),
        ))
    }
}

/// A key set in the user environment is a sign-in. This process may have been
/// started before that variable existed, so `missing_keys` hands it to the
/// child. An added account has its own login, and nothing else counts there.
fn set_environment(
    command: &mut Command,
    opts: &SpawnOptions,
    missing_keys: impl FnOnce() -> Vec<(String, std::ffi::OsString)>,
) {
    command.envs(opts.extra_env.iter().map(|(name, value)| (name, value)));
    match &opts.account {
        Some(account) => account.apply(command),
        None => {
            command.envs(missing_keys());
        }
    }
}

/// Build the prompt file contents: raw text when no pictures are attached, or
/// an Anthropic-shaped user message JSON payload when pictures are present.
fn encode_prompt_payload(prompt: &Prompt) -> Result<(String, bool), DriverError> {
    if prompt.images.is_empty() {
        return Ok((prompt.text.clone(), false));
    }
    validate_images(&prompt.images)?;
    let mut content = Vec::with_capacity(prompt.images.len() + 1);
    if !prompt.text.is_empty() {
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
    let payload = json!({
        "role": "user",
        "content": content,
    })
    .to_string();
    Ok((payload, true))
}

fn validate_images(images: &[Image]) -> Result<(), DriverError> {
    if images.len() > MAX_PROMPT_IMAGES {
        return Err(DriverError::Harness(format!(
            "Grok Build accepts at most {MAX_PROMPT_IMAGES} pictures per message"
        )));
    }
    for (idx, image) in images.iter().enumerate() {
        let n = idx + 1;
        if !matches!(
            image.mime.as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        ) {
            return Err(DriverError::Harness(format!(
                "Grok Build attachment {n} has unsupported media type '{}' - only PNG, JPEG, GIF, and WebP pictures are accepted",
                image.mime
            )));
        }
        if !is_valid_base64(&image.data) {
            return Err(DriverError::Harness(format!(
                "Grok Build picture {n} does not carry valid base64 data"
            )));
        }
        if image.data.len() > MAX_IMAGE_BASE64_BYTES {
            return Err(DriverError::Harness(format!(
                "Grok Build picture {n} exceeds the 5 MB attachment limit"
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

/// The argv after the executable, in grok's print-mode shape.
///
/// The prompt is a file the CLI reads (`--prompt-file`), never a word in here:
/// chat text and base64 pictures are arbitrary, and `--single <prompt>` would
/// put them where grok's parser looks for options.
fn build_args(
    opts: &SpawnOptions,
    resume: Option<&str>,
    prompt_file: &std::path::Path,
    prompt_json: bool,
) -> Result<Vec<std::ffi::OsString>, DriverError> {
    let mut args: Vec<std::ffi::OsString> = vec![
        "--output-format".into(),
        "streaming-messages-json".into(),
        "--cwd".into(),
        opts.cwd.as_os_str().to_owned(),
    ];
    if let Some(model) = &opts.model {
        push_word(&mut args, "--model", model)?;
    }
    if let Some(mode) = &opts.permission_mode {
        push_word(&mut args, "--permission-mode", grok_permission_flag(mode))?;
    }
    if let Some(effort) = &opts.effort {
        // The harness's own effort word, verbatim. The console offers the
        // tiers grok's catalog names; before this flag the pick did nothing.
        push_word(&mut args, "--reasoning-effort", effort)?;
    }
    if opts.include_deltas {
        // Grok emits text and thinking deltas only with this flag; without
        // it the reply arrives whole and the delta branches are dead code.
        args.push("--include-partial-messages".into());
    }
    if let Some(resume) = resume {
        // grok's own UUID session id - value form, no flag surface.
        push_word(&mut args, "--resume", resume)?;
    }
    if prompt_json {
        args.push("--prompt-json".into());
    }
    args.push("--prompt-file".into());
    args.push(prompt_file.as_os_str().to_owned());
    Ok(args)
}

/// The agent file that goes with a prompt file.
fn agent_file(prompt_file: &std::path::Path) -> std::path::PathBuf {
    prompt_file.with_extension("agent.md")
}

/// Runs the turn as that agent. A tool Grok would ask about ends the turn, as
/// nobody can answer, so the ones that need no question are named.
fn agent_args(file: &std::path::Path, allowed: &[String]) -> Vec<std::ffi::OsString> {
    let mut args = vec!["--agent".into(), file.as_os_str().to_owned()];
    for tool in allowed {
        args.extend(["--allow".into(), tool.into()]);
    }
    args
}

fn remove_turn_files(prompt_file: &std::path::Path) {
    let _ = std::fs::remove_file(agent_file(prompt_file));
    let _ = std::fs::remove_file(prompt_file);
}

/// Grok takes hooks and MCP servers for one process only from the agent it
/// runs as. So the file is the user's own default agent with these added, or
/// one that adds to Grok's prompt. None when the user's cannot be told or
/// added to: their agent matters more than the plugins' hooks.
fn agent_definition(opts: &SpawnOptions) -> Option<String> {
    let hook = opts.tool_hook.as_ref()?;
    let named = std::env::var("GROK_AGENT").ok();
    let home = opts.account_home().map(std::path::Path::to_path_buf);
    let agent = match home.or_else(config::home) {
        Some(home) => config::default_agent(&home, &opts.cwd, named.as_deref()),
        None => DefaultAgent::Grok,
    };
    let base = match agent {
        DefaultAgent::Grok => {
            "---\nname: grok-build\ndescription: Grok Build in RMA\npromptMode: extend\n---\n"
                .into()
        }
        DefaultAgent::File(path) => std::fs::read_to_string(path).ok()?,
        DefaultAgent::Unclear => return None,
    };
    with_hook(&base, hook, &opts.mcp_servers)
}

/// `agent` with the hook and the servers added to its frontmatter, as JSON,
/// which is YAML too. Only for one whose settings leave both free: hooks or
/// servers of its own would be there twice, and a list of tools could shut the
/// servers' out.
fn with_hook(
    agent: &str,
    hook: &openremote_harness::ToolHook,
    servers: &[openremote_harness::McpServer],
) -> Option<String> {
    let agent = agent.replace("\r\n", "\n");
    let (settings, prompt) = agent.strip_prefix("---\n")?.split_once("\n---\n")?;
    let plain = settings.lines().all(|line| {
        let key = line.split(':').next().unwrap_or_default();
        line.trim().is_empty()
            || line.starts_with([' ', '\t', '#'])
            || matches!(key, "name" | "description" | "promptMode" | "model")
    });
    if !plain {
        return None;
    }
    let every_tool = json!([{"matcher": "*", "hooks": [{
        "type": "command",
        "command": hook.command,
        "args": hook.args,
        "timeout": openremote_harness::ToolHook::TIMEOUT_SECS,
    }]}]);
    let hooks = json!({
        "PreToolUse": every_tool,
        "PostToolUse": every_tool,
        "PostToolUseFailure": every_tool,
    });
    let servers: Vec<Value> = servers
        .iter()
        .map(|s| json!({s.id.as_str(): {"command": s.command, "args": s.args}}))
        .collect();
    Some(format!(
        "---\n{settings}\nhooks: {hooks}\nmcpServers: {}\n---\n{prompt}",
        Value::Array(servers)
    ))
}

/// Translate OpenRemote's canonical permission mode ids into Grok Build's
/// `--permission-mode` CLI values while accepting legacy native words verbatim.
fn grok_permission_flag(mode: &str) -> &str {
    match mode {
        "manual" => "default",
        "accept_edits" => "acceptEdits",
        word if openremote_core::model::plan_base(word).is_some() => "plan",
        "plan" => "plan",
        "auto" => "auto",
        "bypass_permissions" => "bypassPermissions",
        other => other,
    }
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

/// A fresh path for one prompt, in the OS temp folder.
///
/// Not the workspace: that folder is the user's own project, and a chat has no
/// business writing files into it. Not a fixed name either: the counter and
/// the process id keep two turns, and two daemons, apart.
fn prompt_path(is_json: bool) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let ext = if is_json { "prompt.json" } else { "prompt" };
    std::env::temp_dir().join(format!("openremote-grok-{}-{n}.{ext}", std::process::id()))
}

/// Write the prompt where the CLI reads it.
///
/// `create_new` refuses a path that already exists instead of following
/// whatever sits there, so nothing planted by another process can redirect the
/// write; a failed write leaves no half file behind. On unix the file is
/// owner-only: for the length of the turn the prompt sits in a temp directory
/// other users can list, and the argv it replaces was never that exposed.
fn write_prompt(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(e) = file.write_all(text.as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

/// Write the prompt to a fresh path, and say which one.
fn write_prompt_fresh(text: &str, is_json: bool) -> Result<std::path::PathBuf, DriverError> {
    claim_prompt_file(text, || prompt_path(is_json))
}

/// Claim a path nobody holds, and write the prompt into it.
///
/// A file left behind by a daemon that died with a turn open can own the name
/// this process is about to use, once the pid comes back and the counter
/// starts over, so a taken name earns one more try instead of a turn that
/// fails with "file exists". One retry is enough: the counter and the pid
/// together make a second collision a coincidence, not a pattern.
fn claim_prompt_file(
    text: &str,
    mut next_path: impl FnMut() -> std::path::PathBuf,
) -> Result<std::path::PathBuf, DriverError> {
    let mut attempt = 0;
    loop {
        let path = next_path();
        match write_prompt(&path, text) {
            Ok(()) => return Ok(path),
            Err(e) if attempt == 0 && e.kind() == std::io::ErrorKind::AlreadyExists => {
                attempt += 1;
            }
            Err(e) => return Err(DriverError::Spawn(format!("grok prompt file: {e}"))),
        }
    }
}

/// Removes the prompt file when the turn's reader ends - early return, EOF or
/// kill alike.
struct PromptFile(Option<std::path::PathBuf>);

impl Drop for PromptFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            remove_turn_files(&path);
        }
    }
}

/// The title Grok gave a conversation, from its own history: a folder for each
/// place it worked in, and in that one for each conversation.
fn saved_title(home: &std::path::Path, conversation: &str) -> Option<String> {
    let one_name = !conversation.starts_with('.') && !conversation.contains(['/', '\\', ':']);
    let places = std::fs::read_dir(home.join("sessions")).ok()?;
    let summary = places
        .filter_map(|place| Some(place.ok()?.path().join(conversation).join("summary.json")))
        .find(|file| one_name && file.is_file())?;
    let summary: serde_json::Value = serde_json::from_slice(&std::fs::read(summary).ok()?).ok()?;
    let title = summary.get("generated_title")?.as_str()?.trim();
    (!title.is_empty()).then(|| title.to_string())
}

async fn read_prompt(
    mut reader: openremote_harness::LineReader<BufReader<tokio::process::ChildStdout>>,
    tx: mpsc::Sender<DriverEvent>,
    shared: Arc<Shared>,
    prompt_file: std::path::PathBuf,
    home: Option<PathBuf>,
) {
    let _prompt_file = PromptFile(Some(prompt_file));
    let mut saw_result = false;
    // Tool names by call id, for the results. One process runs one prompt,
    // so a call and its result always meet in the same reader.
    let mut tool_names: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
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
        let Some(frame) = wire::parse_frame(&line) else {
            continue;
        };
        match frame {
            wire::Frame::Init {
                session_id,
                model,
                permission_mode,
                slash_commands,
            } => {
                // The first init names the conversation - that fact rides
                // to the supervisor. Every init refreshes the resume ref
                // (a resumed process may mint its own id); repeats do not
                // re-emit.
                let first = shared.session_ref.lock().unwrap().is_none();
                *shared.session_ref.lock().unwrap() = Some(session_id.clone());
                if first {
                    let permission_mode = permission_mode.map(|mode| {
                        openremote_core::model::normalize_canonical_permission(&mode)
                            .map(str::to_string)
                            .unwrap_or(mode)
                    });
                    let _ = tx
                        .send(DriverEvent::Initialized {
                            session_ref: session_id,
                            model,
                            permission_mode,
                        })
                        .await;
                }
                // Grok lists the commands this session can run on every
                // init, the same field claude uses. Grok has no way to ask
                // for that list before a chat runs, so this frame is where
                // the composer's / menu learns it.
                if !slash_commands.is_empty()
                    && tx
                        .send(DriverEvent::CommandsListed {
                            names: slash_commands,
                        })
                        .await
                        .is_err()
                {
                    return;
                }
            }
            wire::Frame::Assistant {
                content,
                parent_tool_use_id,
                ..
            } => {
                let subagent = parent_tool_use_id.is_some();
                for text in wire::block_texts(&content) {
                    let said = DriverEvent::AssistantText { text }.of_subagent(subagent);
                    if tx.send(said).await.is_err() {
                        return;
                    }
                }
                // Grok shares claude's wire shape - thinking blocks ride
                // the same content array when the model shares them.
                for text in wire::block_thinking(&content) {
                    let thought = DriverEvent::ReasoningText { text }.of_subagent(subagent);
                    if tx.send(thought).await.is_err() {
                        return;
                    }
                }
                // Each call the model made, with Grok's own tool name and
                // id. The result arrives later in a `user` frame carrying
                // the same id, which is how the card finds its call.
                for (tool_use_id, name, input) in wire::tool_use_blocks(&content) {
                    tool_names.insert(tool_use_id.clone(), name.clone());
                    if tx
                        .send(DriverEvent::ToolStarted {
                            tool_use_id,
                            name,
                            input,
                            parent_call_id: parent_tool_use_id.clone(),
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
            wire::Frame::UserToolResults {
                content,
                parent_tool_use_id,
            } => {
                for block in wire::tool_result_blocks(&content) {
                    // A result whose call this process never reported keeps
                    // an empty name rather than a guessed one: a file edit
                    // labelled as a shell command misleads more than a card
                    // with no label.
                    let name = tool_names
                        .get(&block.tool_use_id)
                        .cloned()
                        .unwrap_or_default();
                    if tx
                        .send(DriverEvent::ToolResult {
                            tool_use_id: block.tool_use_id,
                            name,
                            text: block.text,
                            is_error: block.is_error,
                            images: block.images,
                            parent_call_id: parent_tool_use_id.clone(),
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
            wire::Frame::CompactBoundary => {
                // Grok marks an automatic compaction with the same system
                // frame claude uses.
                if tx.send(DriverEvent::Compacted).await.is_err() {
                    return;
                }
            }
            wire::Frame::Retry { reason, wait_ms } => {
                let _ = tx.send(DriverEvent::Retrying { reason, wait_ms }).await;
            }
            wire::Frame::TextDelta { text, subagent } => {
                let said = DriverEvent::TextDelta { text }.of_subagent(subagent);
                let _ = tx.send(said).await;
            }
            wire::Frame::ThinkingDelta { text, subagent } => {
                let thought = DriverEvent::ReasoningDelta { text }.of_subagent(subagent);
                let _ = tx.send(thought).await;
            }
            wire::Frame::Result {
                subtype,
                terminal_reason,
                is_error,
                usage,
                cost_usd,
                error,
                ..
            } => {
                saw_result = true;
                // The turn's usage is the conversation's context: the SDK's
                // input fields together. The ring was empty because this
                // frame's usage was thrown away.
                if let Some(used) = wire::context_used(usage.as_ref()) {
                    if tx
                        .send(DriverEvent::ContextUsed { used, window: None })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                let coarse = wire::run_outcome(&subtype, terminal_reason.as_deref(), is_error);
                let subtype = wire::outcome_word(subtype, terminal_reason, coarse);
                // Grok shares claude's wire - the turn's cost rides the
                // result frame the same way, when the harness reports it.
                if let Some(cost) = cost_usd {
                    if tx
                        .send(DriverEvent::TurnCost { cost_usd: cost })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                if tx
                    .send(DriverEvent::TurnCompleted {
                        subtype,
                        coarse,
                        is_error,
                        error_message: error.filter(|_| coarse == TurnOutcome::Failed),
                    })
                    .await
                    .is_err()
                {
                    return;
                }
            }
            _ => {}
        }
    }
    // Grok writes the title while it works on the first message, and has it
    // saved when it exits.
    let conversation = shared.session_ref.lock().unwrap().clone();
    if let (true, Some(home), Some(conversation)) = (saw_result, home, conversation) {
        let saved = tokio::task::spawn_blocking(move || saved_title(&home, &conversation));
        if let Ok(Some(title)) = saved.await {
            let _ = tx.send(DriverEvent::TitleReported { title }).await;
        }
    }
    // EOF semantics: the reason decides what the silence meant.
    if !saw_result {
        let reason = *shared.reason.lock().unwrap();
        match reason {
            EofReason::Interrupted => {
                let _ = tx
                    .send(DriverEvent::TurnCompleted {
                        subtype: "interrupted".into(),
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
                        subtype: "failed".into(),
                        coarse: TurnOutcome::Failed,
                        is_error: true,
                        error_message: Some("grok exited before the turn finished".to_string()),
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
    // Once a turn: each refused call shows by itself as well.
    let mut told = false;
    loop {
        let line = match reader.next_line().await {
            Ok(None) | Err(_) => break,
            Ok(Some(line)) => line,
        };
        if line.is_empty() {
            continue;
        }
        if let Some(message) = refusal(&line).filter(|_| !std::mem::replace(&mut told, true)) {
            if tx.send(DriverEvent::Problem { message }).await.is_err() {
                return;
            }
        }
        if tx.send(DriverEvent::Stderr { line }).await.is_err() {
            return;
        }
    }
}

/// Print mode cannot ask. It refuses the call and says so on stderr only:
/// `permission required: Edit calc.py was not run, as a headless run ...`.
fn refusal(line: &str) -> Option<String> {
    let (what, _) = line
        .trim()
        .strip_prefix("permission required: ")?
        .rsplit_once(" was not run, ")?;
    Some(format!(
        "Grok needed permission for this: {what}. It cannot ask for it from RMA, so that part \
         was not done. To let it, set this chat's permissions to Auto or Bypass permissions, \
         then send \"continue\"."
    ))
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
    fn the_title_is_read_from_groks_own_history_of_that_conversation() {
        let home = std::env::temp_dir().join(format!("rma-grok-titles-{}", std::process::id()));
        let place = home.join("sessions").join("C%3A%5Cwork");
        for (id, summary) in [
            ("named", r#"{"generated_title":" Fix login "}"#),
            ("unnamed", r#"{"generated_title":""}"#),
            ("older", "{}"),
        ] {
            std::fs::create_dir_all(place.join(id)).unwrap();
            std::fs::write(place.join(id).join("summary.json"), summary).unwrap();
        }
        assert_eq!(saved_title(&home, "named").as_deref(), Some("Fix login"));
        for id in ["unnamed", "older", "missing", "../C%3A%5Cwork/named"] {
            assert_eq!(saved_title(&home, id), None, "{id}");
        }
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn only_a_refused_call_is_told_from_stderr() {
        let told = refusal(
            "permission required: Edit calc.py was not run, as a headless run cannot ask for approval",
        );
        assert!(told.is_some_and(|told| told.contains("for this: Edit calc.py. It cannot ask")));
        assert_eq!(refusal("warning: permission required somewhere"), None);
    }

    #[test]
    fn a_key_in_the_environment_is_for_the_persons_own_login_only() {
        let mut opts = opts(None, None);
        opts.extra_env = vec![("XAI_API_KEY".into(), "made-up".into())];
        let key = |opts: &SpawnOptions| {
            let mut command = Command::new("grok");
            set_environment(&mut command, opts, || {
                vec![("XAI_API_KEY".into(), "also-made-up".into())]
            });
            command
                .as_std()
                .get_envs()
                .find(|(name, _)| *name == "XAI_API_KEY")
                .map(|(_, value)| value.is_some())
        };
        assert_eq!(key(&opts), Some(true));
        opts.account = Some(openremote_harness::AccountLaunch {
            remove_env: vec!["XAI_API_KEY".into()],
            ..Default::default()
        });
        assert_eq!(key(&opts), Some(false));
    }

    #[test]
    fn the_prompt_is_a_file_and_never_an_argv_word() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("prompt.txt");
        let exploit = "--dangerously-skip-permissions fix the build";
        write_prompt(&path, exploit).expect("prompt file");
        assert_eq!(std::fs::read_to_string(&path).expect("read back"), exploit);

        let args = build_args(
            &opts(Some("grok-4.7"), Some("default")),
            Some("0b1c"),
            &path,
            false,
        )
        .expect("args build");
        let words: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        // grok's documented data path: the flag names the file, and only the
        // path rides the command line.
        let at = words
            .iter()
            .position(|word| word == "--prompt-file")
            .expect("the prompt goes in a file");
        assert_eq!(words[at + 1], path.to_string_lossy());
        assert!(!words.iter().any(|word| word == "--single"));
        for word in &words {
            assert!(!word.contains("--dangerously-skip-permissions"), "{word}");
            assert!(!word.contains("fix the build"), "{word}");
        }
    }

    #[test]
    fn canonical_permission_modes_translate_to_grok_cli_flags() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("prompt.txt");
        write_prompt(&path, "hi").expect("prompt file");
        for (canonical, expected_flag) in [
            ("manual", "default"),
            ("accept_edits", "acceptEdits"),
            ("plan", "plan"),
            ("auto", "auto"),
            ("bypass_permissions", "bypassPermissions"),
        ] {
            let words: Vec<String> = build_args(&opts(None, Some(canonical)), None, &path, false)
                .expect("args build")
                .into_iter()
                .map(|w| w.to_string_lossy().into_owned())
                .collect();
            let pos = words
                .iter()
                .position(|w| w == "--permission-mode")
                .expect("--permission-mode flag");
            assert_eq!(words[pos + 1], expected_flag, "{canonical} -> {words:?}");
        }
    }

    #[test]
    fn a_dash_leading_word_is_refused_before_it_reaches_argv() {
        let path = std::path::PathBuf::from("/tmp/openremote.prompt");
        assert!(build_args(&opts(Some("--always-approve"), None), None, &path, false).is_err());
        assert!(build_args(&opts(None, Some("-x")), None, &path, false).is_err());
        assert!(
            build_args(
                &opts(None, None),
                Some("--dangerously-skip-permissions"),
                &path,
                false,
            )
            .is_err()
        );
    }

    #[test]
    fn the_users_agent_keeps_its_words_and_gets_the_hook() {
        let hook = openremote_harness::ToolHook {
            command: "rma".into(),
            args: vec!["chat-hook".into()],
        };
        let servers = [openremote_harness::McpServer {
            id: "openremote".into(),
            command: "rma".into(),
            args: vec!["mcp".into()],
        }];
        let mine = "---\r\nname: mine\r\ndescription: >\r\n  My own\r\n---\r\nSpeak plainly.\r\n";
        let made = with_hook(mine, &hook, &servers).expect("a plain agent");
        let (settings, prompt) = made.split_once("\n---\n").unwrap();
        assert!(settings.starts_with("---\nname: mine\ndescription: >\n  My own\nhooks: {"));
        assert!(
            settings.ends_with(r#"mcpServers: [{"openremote":{"args":["mcp"],"command":"rma"}}]"#)
        );
        assert_eq!(prompt, "Speak plainly.\n");
        for own in [
            "hooks: {}",
            "mcpServers: []",
            "tools: Read",
            "\"hooks\": {}",
        ] {
            let agent = format!("---\nname: mine\n{own}\n---\nHi\n");
            assert_eq!(with_hook(&agent, &hook, &servers), None, "{own}");
        }
        assert_eq!(with_hook("Just words", &hook, &servers), None);
    }

    #[test]
    fn the_tools_that_need_no_question_go_with_the_agent() {
        let allowed = ["mcp__openremote__read_chat".to_string()];
        assert_eq!(
            agent_args(std::path::Path::new("a.md"), &allowed),
            ["--agent", "a.md", "--allow", "mcp__openremote__read_chat"]
        );
    }

    #[test]
    fn mcp_servers_ride_only_with_the_hook() {
        let mut opts = opts(None, None);
        opts.mcp_servers.push(openremote_harness::McpServer {
            id: "openremote".into(),
            command: "rma".into(),
            args: Vec::new(),
        });
        let (driver, _rx) =
            Driver::spawn(&Resolution::Executable("grok".into()), opts).expect("a driver");
        assert!(!driver.rides_mcp());
    }

    #[test]
    fn a_prompt_file_is_created_fresh_and_never_written_over_a_link() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("prompt.txt");
        write_prompt(&path, "one").expect("first write");
        // A second write at the same path refuses instead of following
        // whatever is there now.
        assert!(write_prompt(&path, "two").is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("read back"), "one");
    }

    #[test]
    fn the_prompt_file_goes_when_the_turn_ends() {
        // The removal rides a drop guard, so this is the test that fails if
        // someone moves the guard off the turn's reader: the prompt would
        // outlive the turn in a temp directory.
        let path = write_prompt_fresh("hello", false).expect("prompt file");
        assert!(path.exists(), "the CLI has something to read");
        drop(PromptFile(Some(path.clone())));
        assert!(!path.exists(), "the turn's end takes the prompt with it");
    }

    #[test]
    fn a_stale_prompt_file_costs_one_retry_and_no_turn() {
        // A daemon that died with a turn open leaves its prompt behind; once
        // the pid comes back and the counter restarts, the next turn's first
        // name is taken. One more try, and the turn runs.
        let dir = tempfile::tempdir().expect("temp dir");
        let stale = dir.path().join("openremote-grok-stale.prompt");
        std::fs::write(&stale, "from a daemon that died").expect("stale file");
        let fresh = dir.path().join("openremote-grok-fresh.prompt");
        let mut names = vec![stale.clone(), fresh.clone()].into_iter();
        let claimed = claim_prompt_file("hello", || names.next().expect("two names"))
            .expect("the second name is free");
        assert_eq!(claimed, fresh);
        assert_eq!(std::fs::read_to_string(&fresh).expect("read back"), "hello");
        // The stale file is left alone: it is evidence, not ours to overwrite.
        assert_eq!(
            std::fs::read_to_string(&stale).expect("stale kept"),
            "from a daemon that died"
        );
    }

    #[test]
    fn grok_effort_and_deltas_ride_the_argv_when_set() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("prompt.txt");
        write_prompt(&path, "hi").expect("prompt file");

        let mut with_effort = opts(Some("grok-4.7"), None);
        with_effort.effort = Some("high".into());
        with_effort.include_deltas = true;
        let words: Vec<String> = build_args(&with_effort, None, &path, false)
            .expect("args build")
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        let at = words
            .iter()
            .position(|word| word == "--reasoning-effort")
            .expect("effort passes the harness's own flag");
        assert_eq!(words[at + 1], "high");
        assert!(
            words
                .iter()
                .any(|word| word == "--include-partial-messages")
        );

        // Unset: neither flag appears, so the harness's own default holds.
        let plain = opts(Some("grok-4.7"), None);
        let words: Vec<String> = build_args(&plain, None, &path, false)
            .expect("args build")
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        assert!(!words.iter().any(|word| word == "--reasoning-effort"));
        assert!(
            !words
                .iter()
                .any(|word| word == "--include-partial-messages")
        );
    }

    #[test]
    fn a_dash_leading_effort_is_refused_like_every_other_word() {
        let path = std::path::PathBuf::from("/tmp/openremote.prompt");
        let mut opts = opts(Some("grok-4.7"), None);
        opts.effort = Some("--dangerously-skip-permissions".into());
        assert!(build_args(&opts, None, &path, false).is_err());
    }

    #[test]
    fn image_prompts_encode_anthropic_blocks_and_never_ride_argv() {
        let prompt = Prompt {
            text: "inspect this screenshot".into(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "iVBORw0KGgo=".into(),
                path: None,
            }],
        };
        let (payload, is_json) = encode_prompt_payload(&prompt).expect("encodes image prompt");
        assert!(is_json);
        let parsed: Value = serde_json::from_str(&payload).expect("valid json");
        assert_eq!(parsed["role"], "user");
        assert_eq!(
            parsed["content"][0],
            json!({"type": "text", "text": "inspect this screenshot"})
        );
        assert_eq!(
            parsed["content"][1],
            json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": "iVBORw0KGgo="
                }
            })
        );

        let path = std::path::PathBuf::from("/tmp/openremote.prompt.json");
        let args = build_args(&opts(Some("grok-4.7"), None), None, &path, true).expect("args");
        let words: Vec<String> = args
            .iter()
            .map(|w| w.to_string_lossy().into_owned())
            .collect();
        assert!(words.iter().any(|w| w == "--prompt-json"));
        assert!(!words.iter().any(|w| w.contains("iVBORw0KGgo=")));

        // Image-only prompt omits empty filler text block.
        let image_only = Prompt {
            text: String::new(),
            images: vec![Image {
                mime: "image/webp".into(),
                data: "UklGRg==".into(),
                path: None,
            }],
        };
        let (payload, _) = encode_prompt_payload(&image_only).expect("image-only");
        let parsed: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed["content"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["content"][0]["type"], "image");
    }

    #[test]
    fn non_image_and_oversized_attachments_are_refused() {
        let bad_mime = Prompt {
            text: "hi".into(),
            images: vec![Image {
                mime: "image/svg+xml".into(),
                data: "PHN2Zz4=".into(),
                path: None,
            }],
        };
        assert!(encode_prompt_payload(&bad_mime).is_err());

        let too_big = Prompt {
            text: "hi".into(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "A".repeat(MAX_IMAGE_BASE64_BYTES + 4),
                path: None,
            }],
        };
        assert!(encode_prompt_payload(&too_big).is_err());

        let bad_b64 = Prompt {
            text: "hi".into(),
            images: vec![Image {
                mime: "image/png".into(),
                data: "not!valid@base64".into(),
                path: None,
            }],
        };
        assert!(encode_prompt_payload(&bad_b64).is_err());
    }
}
