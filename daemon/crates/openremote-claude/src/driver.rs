//! The session driver: one persistent harness process per session.
//!
//! Spawn contract ported from the SDK: argv order, `CLAUDE_CODE_ENTRYPOINT`
//! set, inherited `CLAUDECODE` stripped (so the child doesn't think it
//! lives inside a Claude Code parent), `PWD` pinned to the workspace,
//! approvals enabled through `--permission-prompt-tool stdio`. Stdout
//! lines accept both `\r\n` and `\n` - the ICRNL lesson.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use openremote_core::{DecisionKind, DecisionOption, TurnOutcome};
use openremote_harness::paths::app_command;
use openremote_harness::{
    DriverError, DriverEvent, Prompt, Resolution, SessionSettings, SpawnOptions, kill_tree,
};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex, mpsc, oneshot};

use crate::context::{ContextMeter, Reading};
use crate::frames::{self, Frame};
use crate::grant;
use crate::turn::TurnGate;
use openremote_harness::context::ContextUsage;
use openremote_harness::events::{ApprovalRequest, DecisionSpec};
use openremote_harness::tasks::TaskAnswer;

/// Who waits for which `get_context_usage` answer, by request id.
type ContextAsks = Arc<std::sync::Mutex<HashMap<String, oneshot::Sender<ContextUsage>>>>;
/// The same for what is asked about a task.
type TaskAsks = Arc<std::sync::Mutex<HashMap<String, oneshot::Sender<Result<String, String>>>>>;

pub struct Driver {
    /// Shared with the task that writes the reader's own answers.
    stdin: Arc<Mutex<ChildStdin>>,
    child: Arc<Mutex<Child>>,
    next_request_id: u64,
    /// Messages written to the CLI so far, shared with the reader, which
    /// counts the ones the CLI has taken up (see [`TurnGate`]).
    written: Arc<AtomicU64>,
    /// Settings commands written and not yet answered: the reader takes
    /// one off for each answer, which ends no turn.
    commands: Arc<AtomicU64>,
    /// The user pressed Stop: the reader ends a turn that has no run left to
    /// end it.
    stopping: Arc<AtomicBool>,
    context_asks: ContextAsks,
    task_asks: TaskAsks,
    /// The process was started to guess the user's next message.
    suggests: bool,
}

/// What the ids of requests start with whose answer says nothing. The reader
/// passes over it: any other answer can end a stopped turn.
const UNHEARD: &str = "or-unheard-";

impl Driver {
    /// Spawn the harness process and start its reader loops. Returns the
    /// driver (for steering) and the event stream (for observing).
    pub fn spawn(
        resolution: &Resolution,
        opts: SpawnOptions,
    ) -> Result<(Self, mpsc::Receiver<DriverEvent>), DriverError> {
        let (program, mut argv): (std::path::PathBuf, Vec<std::ffi::OsString>) = match resolution {
            Resolution::Executable(path) => (path.clone(), Vec::new()),
            Resolution::NodeScript { node, script } => {
                (node.clone(), vec![script.as_os_str().to_os_string()])
            }
            Resolution::Unavailable => {
                return Err(DriverError::Spawn("claude CLI not found".to_string()));
            }
        };
        if let Some(account) = &opts.account {
            argv.extend(account.args.iter().map(Into::into));
        }
        argv.extend(build_argv(&opts)?);

        let mut command = app_command(&program);
        set_environment(&mut command, &opts)?;
        command
            .args(&argv)
            .current_dir(&opts.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Windows: no console flash, no Ctrl-C from a shared console; the
        // why lives on openremote_harness::creation_flags.
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());
        // env::vars is not used on purpose; the child inherits the rest.
        let mut child = command
            .spawn()
            .map_err(|e| DriverError::Spawn(format!("{program:?}: {e}")))?;
        let stdin = child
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

        let (tx, rx) = mpsc::channel(256);
        let child = Arc::new(Mutex::new(child));
        let written = Arc::new(AtomicU64::new(0));
        let commands = Arc::new(AtomicU64::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let stdin = Arc::new(Mutex::new(stdin));
        let context_asks = ContextAsks::default();
        let task_asks = TaskAsks::default();
        tokio::spawn(read_stdout(
            openremote_harness::LineReader::new(BufReader::new(stdout)),
            tx.clone(),
            TurnGate::new(Arc::clone(&written), Arc::clone(&stopping)),
            Arc::clone(&commands),
            Arc::clone(&context_asks),
            Arc::clone(&task_asks),
            answer_for_the_reader(Arc::downgrade(&stdin)),
        ));
        tokio::spawn(read_stderr(
            openremote_harness::LineReader::new(BufReader::new(stderr)),
            tx,
        ));
        Ok((
            Self {
                stdin,
                child,
                next_request_id: 0,
                written,
                commands,
                stopping,
                context_asks,
                task_asks,
                suggests: opts.prompt_suggestions,
            },
            rx,
        ))
    }

    /// Queue one user message, with its pictures as image blocks; the CLI
    /// runs it as a turn.
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        // Counted before it is written, so the reader can never see the
        // CLI take up a message it has not heard of. A slash command is
        // left out: the CLI runs one on the spot and does not echo it.
        if !prompt.text.trim_start().starts_with('/') {
            self.written.fetch_add(1, Ordering::SeqCst);
        }
        self.write_line(frames::prompt_envelope(prompt)).await
    }

    /// A message of words alone - the slash commands below. Counted, so the
    /// reader knows the CLI's answer to it is not the end of a turn.
    async fn send_text(&mut self, text: &str) -> Result<(), DriverError> {
        self.commands.fetch_add(1, Ordering::SeqCst);
        let written = self.write_line(frames::user_envelope(text)).await;
        if written.is_err() {
            answered_a_command(&self.commands);
        }
        written
    }

    /// Claude's stream-json control protocol has no model, effort, or fast
    /// field after spawn. Those ride argv and `--settings` at process start
    /// (`--resume` keeps them). But the CLI's own slash commands speak the
    /// same user-message wire (`/model <id>`, `/effort <level>`, `/fast`)
    /// and answer with a synthetic confirmation - the daemon sends those
    /// as one-off turns; the fresh init frame that follows carries the new
    /// model, which the pump folds into the session.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        // One slash command per user envelope - the wire takes a single
        // command per turn, so each field rides its own prompt.
        if let Some(model) = &settings.model {
            self.send_text(&format!("/model {model}")).await?;
        }
        if let Some(effort) = &settings.effort {
            self.send_text(&format!("/effort {effort}")).await?;
        }
        if let Some(fast) = &settings.fast {
            // `/fast` toggles; an explicit off has no word - skip and let
            // the console's fast control stay start-time only.
            if *fast {
                self.send_text("/fast").await?;
            }
        }
        Ok(())
    }

    /// Set the size the CLI summarizes at, or let it pick. Its own command
    /// keeps the choice in the user's Claude settings, for every chat.
    pub async fn set_auto_compact(&mut self, size: Option<u64>) -> Result<(), DriverError> {
        let word = size.map_or_else(|| "auto".to_string(), |size| size.to_string());
        self.send_text(&format!("/autocompact {word}")).await
    }

    /// Stop or go on guessing the user's next message. A process started
    /// without the guesses has none to pause; its next start decides.
    pub async fn set_prompt_suggestions(&mut self, on: bool) -> Result<(), DriverError> {
        if !self.suggests {
            return Ok(());
        }
        let request_id = format!("{UNHEARD}{}", self.next_request_id);
        self.next_request_id += 1;
        self.write_line(frames::pause_suggestions_envelope(&request_id, !on))
            .await
    }

    /// Ask what fills the context. The CLI answers beside whatever it is
    /// doing; the reader hands the answer to the returned receiver, which
    /// closes unanswered when the CLI knows no such request.
    pub async fn ask_context(&mut self) -> Result<oneshot::Receiver<ContextUsage>, DriverError> {
        let request_id = format!("or-{}", self.next_request_id);
        self.next_request_id += 1;
        let (tx, rx) = oneshot::channel();
        {
            let mut asks = lock_asks(&self.context_asks);
            // An ask nobody waits for any more was never answered.
            asks.retain(|_, ask| !ask.is_closed());
            asks.insert(request_id.clone(), tx);
        }
        self.write_line(frames::context_usage_envelope(&request_id))
            .await?;
        Ok(rx)
    }

    /// End one background command. The receiver gets the CLI's answer.
    pub async fn stop_task(&mut self, task_id: &str) -> Result<TaskAnswer, DriverError> {
        let (request_id, answer) = self.task_ask();
        self.write_line(frames::stop_task_envelope(&request_id, task_id))
            .await?;
        Ok(answer)
    }

    /// Ask for the end of what a command wrote.
    pub async fn ask_task_output(&mut self, task_id: &str) -> Result<TaskAnswer, DriverError> {
        let (request_id, answer) = self.task_ask();
        self.write_line(frames::task_output_envelope(&request_id, task_id))
            .await?;
        Ok(answer)
    }

    /// Ask for the chat's title, or for a new one made from `about`.
    pub async fn ask_title(
        &mut self,
        about: &str,
        again: bool,
    ) -> Result<openremote_harness::titles::TitleAnswer, DriverError> {
        let (request_id, answer) = self.task_ask();
        self.write_line(frames::title_envelope(&request_id, about, !again))
            .await?;
        Ok(answer)
    }

    /// Show a title in Claude Code's own list too. An older one that cannot
    /// says so to nobody.
    pub async fn keep_title(&mut self, title: &str) -> Result<(), DriverError> {
        let request_id = format!("{UNHEARD}{}", self.next_request_id);
        self.next_request_id += 1;
        self.write_line(frames::rename_envelope(&request_id, title))
            .await
    }

    fn task_ask(&mut self) -> (String, TaskAnswer) {
        let request_id = format!("or-{}", self.next_request_id);
        self.next_request_id += 1;
        let (tx, rx) = oneshot::channel();
        let mut asks = self.task_asks.lock().unwrap_or_else(|e| e.into_inner());
        asks.retain(|_, ask| !ask.is_closed());
        asks.insert(request_id.clone(), tx);
        (request_id, rx)
    }

    /// Ask the CLI to cancel the running turn.
    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        let request_id = format!("or-{}", self.next_request_id);
        self.next_request_id += 1;
        self.stopping.store(true, Ordering::SeqCst);
        self.write_line(frames::interrupt_envelope(&request_id))
            .await
    }

    /// Answer a `can_use_tool` request with the chosen option id.
    /// Approvals answer allow/deny: on allow, `updated_input` defaults to
    /// the original input (CLIs before 2.1.207 reject an allow without
    /// it); on deny the message goes back to the model. AskUserQuestion
    /// requests are the SDK's structured questions: the choice is the
    /// selected option's label and is answered in the SDK's own wire
    /// (allow plus `updatedInput.answers`), never with the approval pair -
    /// a "Postgres" choice must not collapse into a deny.
    /// The chat-wide choice allows the call and grants its suggested rules
    /// for the session (see [`grant`]).
    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
    ) -> Result<(), DriverError> {
        let tool_name = request
            .get("tool_name")
            .and_then(|t| t.as_str())
            .unwrap_or("");
        let original_input = request.get("input").cloned().unwrap_or(Value::Null);
        if tool_name == "AskUserQuestion" {
            use openremote_harness::question::{Response, decode};
            let updated = match decode(choice)? {
                Some(Response::Skip { .. }) => {
                    return self
                        .write_line(frames::can_use_tool_response(
                            harness_ref,
                            false,
                            &original_input,
                            "The user skipped the question.",
                        ))
                        .await;
                }
                Some(Response::Answers { answers }) => {
                    structured_question_input(&original_input, answers)?
                }
                Some(Response::Text { text }) => {
                    let mut updated = original_input
                        .as_object()
                        .cloned()
                        .filter(|input| input.get("questions").is_some_and(Value::is_array))
                        .ok_or_else(openremote_harness::question::invalid)?;
                    updated.insert("response".into(), json!(text));
                    Value::Object(updated)
                }
                None => question_updated_input(&original_input, choice),
            };
            self.write_line(frames::can_use_tool_question_response(
                harness_ref,
                &updated,
            ))
            .await
        } else {
            self.write_line(approval_response(harness_ref, choice, request))
                .await
        }
    }

    /// Kill the harness (its whole process tree on Windows), wait up to 5s
    /// for it to be reaped, and kill again if it was not. Returns the exit
    /// code if reaped. No polite signal goes first: nothing here sends one.
    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        let child = self.child.lock().await;
        kill_and_reap(child).await
    }

    async fn write_line(&mut self, line: String) -> Result<(), DriverError> {
        write_to(&self.stdin, &line).await?;
        Ok(())
    }
}

async fn write_to(stdin: &Mutex<ChildStdin>, line: &str) -> std::io::Result<()> {
    let mut stdin = stdin.lock().await;
    stdin.write_all(line.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await
}

/// Where the reader puts the answers it gives by itself. They are written on
/// a task of their own, so a CLI that is slow to read never stops the reader;
/// and the task lets go of the pipe with the driver.
fn answer_for_the_reader(stdin: Weak<Mutex<ChildStdin>>) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let Some(stdin) = stdin.upgrade() else {
                return;
            };
            if write_to(&stdin, &line).await.is_err() {
                return;
            }
        }
    });
    tx
}

/// The answer to a request RMA has nobody to ask about. Without one the CLI
/// waits for good, and the chat with it. A form an MCP server wants filled in
/// is declined; anything else is said to be unsupported.
fn unsupported_response(request_id: &str, subtype: &str) -> String {
    let response = if subtype == "elicitation" {
        json!({
            "subtype": "success",
            "request_id": request_id,
            "response": {"action": "decline"}
        })
    } else {
        json!({
            "subtype": "error",
            "request_id": request_id,
            "error": format!("RMA does not support the request '{subtype}'")
        })
    };
    json!({"type": "control_response", "response": response}).to_string()
}

/// An added account has the last word: what it takes away stays away.
fn set_environment(command: &mut Command, opts: &SpawnOptions) -> Result<(), DriverError> {
    command
        .envs(opts.extra_env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("CLAUDE_CODE_ENTRYPOINT", "openremote-rs")
        .env_remove("CLAUDECODE")
        .env("PWD", &opts.cwd);
    match (&opts.endpoint, &opts.account) {
        (Some(_), Some(_)) => {
            return Err(DriverError::Harness(
                "choose an App account or a custom endpoint for this chat".into(),
            ));
        }
        (Some(endpoint), None) => crate::connection::apply(endpoint)?.set_env(command),
        (None, Some(account)) => account.apply(command),
        (None, None) => {}
    }
    Ok(())
}

fn lock_asks(
    asks: &ContextAsks,
) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<ContextUsage>>> {
    asks.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Hand a control response to the ask it answers, if it answers one. An
/// error or an unreadable body drops the sender, which ends the wait.
/// False when it answers none.
fn answer_context_ask(asks: &ContextAsks, response: &Value) -> bool {
    let ask = response
        .get("request_id")
        .and_then(Value::as_str)
        .and_then(|id| lock_asks(asks).remove(id));
    let Some(ask) = ask else {
        return false;
    };
    if let Some(usage) = response
        .get("response")
        .and_then(crate::context_usage::read)
    {
        let _ = ask.send(usage);
    }
    true
}

/// The same for a question about a task, or for a title.
fn answer_task_ask(asks: &TaskAsks, response: &Value) -> bool {
    let ask = response
        .get("request_id")
        .and_then(Value::as_str)
        .and_then(|id| asks.lock().unwrap_or_else(|e| e.into_inner()).remove(id));
    let Some(ask) = ask else {
        return false;
    };
    let _ = ask.send(match response.get("subtype").and_then(Value::as_str) {
        Some("success") => Ok(response
            .pointer("/response/output")
            .or_else(|| response.pointer("/response/title"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()),
        _ => Err(response
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("Claude Code did not say why")
            .to_string()),
    });
    true
}

/// The answer to an approval: allow or deny, plus the session's new rules
/// when the chat-wide choice was picked.
fn approval_response(harness_ref: &str, choice: &str, request: &Value) -> String {
    let input = request.get("input").cloned().unwrap_or(Value::Null);
    let Some(permissions) = grant::updated_permissions(choice, request) else {
        let allow = choice == "allow" || choice == grant::CHOICE;
        return frames::can_use_tool_response(harness_ref, allow, &input, "Denied from RMA");
    };
    json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": harness_ref,
            "response": {
                "behavior": "allow",
                "updatedInput": if input.is_null() { json!({}) } else { input },
                "updatedPermissions": permissions
            }
        }
    })
    .to_string()
}

/// The SDK's question answer body: the original input with `answers`
/// added, keyed by the question's own text (the console renders and
/// answers the first question - `decision_spec` serves its options, so
/// its labels are the choice ids). Multiple selections arrive as the
/// labels joined with ", " (the SDK's own accepted textual form for
/// multi-select) and go back as its array form once every segment is an
/// offered label, so a label that itself contains ", " is never split.
/// A hostile shape (no question text) degrades to the original fields
/// without an answers key - never a panic.
fn question_updated_input(original: &Value, choice: &str) -> Value {
    let question_text = original
        .pointer("/questions/0/question")
        .and_then(|q| q.as_str());
    let offered: Vec<&str> = original
        .pointer("/questions/0/options")
        .and_then(|o| o.as_array())
        .map(|opts| {
            opts.iter()
                .filter_map(|o| o.get("label").and_then(|l| l.as_str()))
                .collect()
        })
        .unwrap_or_default();
    let segments: Vec<&str> = choice.split(", ").collect();
    let selected = if !offered.contains(&choice)
        && segments.len() > 1
        && segments.iter().all(|s| offered.contains(s))
    {
        Value::Array(
            segments
                .iter()
                .map(|s| Value::String(s.to_string()))
                .collect(),
        )
    } else {
        Value::String(choice.to_string())
    };
    let mut updated = original.as_object().cloned().unwrap_or_default();
    if let Some(text) = question_text {
        let mut answers = serde_json::Map::new();
        answers.insert(text.to_string(), selected);
        updated.insert("answers".to_string(), Value::Object(answers));
    }
    Value::Object(updated)
}

fn structured_question_input(
    original: &Value,
    answers: Vec<Vec<String>>,
) -> Result<Value, DriverError> {
    use openremote_harness::question::invalid;
    let questions = original
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if questions.len() != answers.len() {
        return Err(invalid());
    }
    let mut mapped = serde_json::Map::new();
    for (question, mut group) in questions.iter().zip(answers) {
        let text = question
            .get("question")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let multi = question
            .get("multiSelect")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let value = if group.len() == 1 {
            json!(group.remove(0))
        } else if multi {
            json!(group)
        } else {
            return Err(invalid());
        };
        mapped.insert(text.to_owned(), value);
    }
    let mut updated = original.clone();
    updated["answers"] = Value::Object(mapped);
    Ok(updated)
}

/// Build the decision spec from a `can_use_tool` request: approvals and
/// questions are one concept; the options are the harness's own words.
fn decision_spec(request: &Value) -> DecisionSpec {
    let tool_name = request
        .get("tool_name")
        .and_then(|t| t.as_str())
        .unwrap_or("tool");
    if tool_name == "AskUserQuestion" {
        // Structured questions ride the same callback: each question's own
        // options become the choices (S6, agent-sdk/user-input).
        let mut options = Vec::new();
        if let Some(questions) = request
            .get("input")
            .and_then(|i| i.get("questions"))
            .and_then(|q| q.as_array())
        {
            if let Some(first) = questions.first() {
                if let Some(question) = first.get("question").and_then(|q| q.as_str()) {
                    if let Some(opts) = first.get("options").and_then(|o| o.as_array()) {
                        for opt in opts {
                            if let Some(label) = opt.get("label").and_then(|l| l.as_str()) {
                                options.push(DecisionOption {
                                    id: label.to_string(),
                                    label: label.to_string(),
                                });
                            }
                        }
                        return DecisionSpec {
                            kind: DecisionKind::Question,
                            options,
                            tool_name: Some(tool_name.to_string()),
                            summary: Some(question.to_string()),
                            interrupts_turn: Vec::new(),
                        };
                    }
                }
            }
        }
        DecisionSpec {
            kind: DecisionKind::Question,
            options: Vec::new(),
            tool_name: Some(tool_name.to_string()),
            summary: None,
            interrupts_turn: Vec::new(),
        }
    } else {
        let summary = request
            .get("input")
            .and_then(|i| i.get("command"))
            .and_then(|c| c.as_str())
            .map(String::from);
        let mut choices = vec![("allow", "Allow"), ("deny", "Deny")];
        if grant::offered(request) {
            choices.insert(1, (grant::CHOICE, grant::LABEL));
        }
        DecisionSpec {
            kind: DecisionKind::Approval,
            options: choices
                .into_iter()
                .map(|(id, label)| DecisionOption {
                    id: id.into(),
                    label: label.into(),
                })
                .collect(),
            tool_name: Some(tool_name.to_string()),
            summary,
            interrupts_turn: Vec::new(),
        }
    }
}

async fn kill_and_reap(
    mut child: tokio::sync::MutexGuard<'_, Child>,
) -> Result<Option<i32>, DriverError> {
    kill_tree(&mut child).await;
    match tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await {
        Ok(Ok(status)) => Ok(status.code()),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => {
            kill_tree(&mut child).await;
            let status = child.wait().await?;
            Ok(status.code())
        }
    }
}

/// "claude 2.1.0" for a failure sentence about an answer this build does not
/// speak, or a phrase that says the version could not be read.
///
/// The version is the whole point of the sentence: an unrecognised answer to
/// our own handshake is nearly always a CLI older than this build, and
/// without the number the console cannot tell that from a harness that
/// genuinely advertises nothing. The probe is `--version`, which prints and
/// exits, so no model runs and no account is touched.
async fn named_cli(resolution: &Resolution) -> String {
    let version = match resolution {
        Resolution::Executable(path) => openremote_harness::cli_version(path, &[]).await,
        Resolution::NodeScript { node, script } => {
            openremote_harness::cli_version(node, &[script.as_os_str().to_os_string()]).await
        }
        Resolution::Unavailable => None,
    };
    match version {
        Some(version) => format!("claude {version}"),
        None => "claude (its version could not be read)".to_string(),
    }
}

/// The model catalog for `/harnesses/claude/models`: a short-lived CLI
/// process, the SDK's `initialize` handshake in, its `models` array out -
/// the same list the CLI's own `/model` picker serves (pick words, display
/// names, effort levels, and its `default` alias - the recommended row a
/// fresh unpicked chat runs). No prompt is ever sent; the process is
/// killed once the catalog lands.
pub async fn models(
    resolution: &Resolution,
) -> Result<Vec<openremote_harness::ModelDescriptor>, DriverError> {
    let Some(response) = handshake(resolution, None, &[], "models").await? else {
        // The CLI read the handshake and exited without answering it: our
        // own `initialize` shape is not one it speaks, which nearly always
        // means a CLI older than this build. An empty catalog here would
        // have reached the console as "this harness ships no models", a
        // sentence about the wrong thing entirely.
        return Err(DriverError::Protocol(format!(
            "{} did not answer the initialize handshake this build speaks; it may be older than this console expects",
            named_cli(resolution).await
        )));
    };
    let Some(list) = catalog_list(&response) else {
        // The handshake answered, the catalog did not: a newer or older
        // shape than the one read here. Naming the CLI and its version is
        // what makes the failure actionable instead of looking like an
        // empty shelf.
        return Err(DriverError::Protocol(format!(
            "{} answered a model list this build does not speak; update the harness CLI",
            named_cli(resolution).await
        )));
    };
    Ok(list.iter().filter_map(catalog_entry).collect())
}

/// The commands and agents a chat in `cwd` would have: the same handshake,
/// run in that folder (its `.claude/` skills and commands count) with the
/// installed plugins loaded as a chat loads them. The answer's `commands`
/// (name, description, argumentHint, aliases) are what a prompt starting
/// `/name` runs; its `agents` are the subagents a prompt can mention.
pub async fn commands(
    resolution: &Resolution,
    cwd: &std::path::Path,
    plugin_dirs: &[std::path::PathBuf],
) -> Result<openremote_harness::CommandCatalog, DriverError> {
    let mut extra: Vec<std::ffi::OsString> = Vec::new();
    for dir in plugin_dirs {
        extra.push("--plugin-dir".into());
        extra.push(dir.as_os_str().to_owned());
    }
    let Some(response) = handshake(resolution, Some(cwd), &extra, "commands").await? else {
        return Ok(openremote_harness::CommandCatalog::default());
    };
    Ok(command_catalog(&response))
}

/// The handshake's payload: current CLIs nest it under the body's own
/// `response` key, older ones answered flat.
fn handshake_body(response: &Value) -> &Value {
    response.get("response").unwrap_or(response)
}

/// The commands and agents in a handshake answer, in the CLI's own words.
fn command_catalog(response: &Value) -> openremote_harness::CommandCatalog {
    let body = handshake_body(response);
    let text = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    let commands = body
        .get("commands")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    Some(openremote_harness::CommandDescriptor {
                        name: text(c, "name")?,
                        description: text(c, "description"),
                        argument_hint: text(c, "argumentHint"),
                        aliases: c
                            .get("aliases")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(|n| n.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let agents = body
        .get("agents")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(openremote_harness::AgentDescriptor {
                        name: text(a, "name")?,
                        description: text(a, "description"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    openremote_harness::CommandCatalog { commands, agents }
}

/// One `initialize` handshake with a short-lived CLI process: the control
/// response body for our request id, `None` when the CLI exited cleanly
/// without answering (a shape we don't speak), an error when it failed.
async fn handshake(
    resolution: &Resolution,
    cwd: Option<&std::path::Path>,
    extra: &[std::ffi::OsString],
    what: &str,
) -> Result<Option<Value>, DriverError> {
    let (program, argv): (std::path::PathBuf, Vec<std::ffi::OsString>) = match resolution {
        Resolution::Executable(path) => (path.clone(), Vec::new()),
        Resolution::NodeScript { node, script } => {
            (node.clone(), vec![script.as_os_str().to_os_string()])
        }
        Resolution::Unavailable => {
            return Err(DriverError::Spawn("claude CLI not found".to_string()));
        }
    };
    let mut command = app_command(&program);
    command
        .args(&argv)
        .args([
            "--output-format",
            "stream-json",
            "--verbose",
            "--input-format",
            "stream-json",
            "--permission-prompt-tool",
            "stdio",
        ])
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    // Windows: no console flash, no Ctrl-C from a shared console; the
    // why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("claude {what}: {e}")))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| DriverError::Spawn("stdin not piped".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;

    // Write the handshake, then read lines until our response id comes back.
    let request_id = "or-probe";
    let envelope = frames::initialize_envelope(request_id);
    let answer = async {
        use tokio::io::AsyncWriteExt;
        stdin.write_all(envelope.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        drop(stdin);

        // The probe's line reads carry the same bound as the session
        // reader: a runaway catalog line is dropped,
        // not buffered.
        let mut lines = openremote_harness::LineReader::new(BufReader::new(stdout));
        while let Some(line) = lines.next_line().await? {
            let Some(frame) = frames::parse_frame(&line) else {
                continue;
            };
            let Frame::ControlResponse { response } = frame else {
                continue; // init banner, hook frames, keep_alive - not ours
            };
            if response.get("request_id").and_then(|r| r.as_str()) != Some(request_id) {
                continue;
            }
            return Ok::<_, std::io::Error>(Some(response));
        }
        Ok(None)
    };
    let (answer, read_err) = match tokio::time::timeout(Duration::from_secs(30), answer).await {
        Ok(Ok(answer)) => (answer, None),
        Ok(Err(e)) => (None, Some(e)),
        // A CLI that never answers the handshake is a failed probe, not
        // an empty advertisement: an empty list reads as "nothing" end to
        // end, and the console would hold it as the harness's answer.
        Err(_) => (
            None,
            Some(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the handshake never answered",
            )),
        ),
    };
    kill_tree(&mut child).await;
    if let Some(e) = read_err {
        return Err(DriverError::Spawn(format!("claude {what}: {e}")));
    }
    if answer.is_none() {
        // No handshake answer landed, so the CLI's own exit is the only
        // verdict left: a nonzero exit (not signed in, a broken install)
        // or a wire it closed without answering is a failed probe -
        // never an advertisement of nothing. A clean exit without an
        // answer keeps the lenient reading (a shape we don't speak,
        // empty beats a guess).
        let status = match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
            Ok(Ok(status)) => status,
            Ok(Err(e)) => return Err(DriverError::Spawn(format!("claude {what}: {e}"))),
            Err(_) => {
                return Err(DriverError::Spawn(format!(
                    "claude {what}: the CLI never exited"
                )));
            }
        };
        if !status.success() {
            return Err(DriverError::Spawn(format!(
                "claude {what}: exited with {}",
                status.code().unwrap_or(-1)
            )));
        }
    }
    Ok(answer)
}

/// The `models` array inside a control response body. Current CLIs nest
/// the handshake's payload under the body's own `response` key
/// (`request_id` rides the body itself); older CLIs answered with
/// `models` flat on the body. Both are honored.
fn catalog_list(response: &Value) -> Option<&Vec<Value>> {
    response
        .pointer("/response/models")
        .and_then(Value::as_array)
        .or_else(|| response.get("models").and_then(Value::as_array))
}

/// One row of the CLI's own `/model` picker: its pick word, display name,
/// and effort words. The `default` alias is the picker's recommended row -
/// the model a fresh unpicked chat runs where config picks none, the one
/// pre-send fact the wire itself holds back until the first turn's init.
/// No explicit default flag rides the array; the alias is the marker.
///
/// The row's `description` opens with the harness's own combined name and
/// version ("Opus 5.5 · Best for everyday, complex tasks"). Where that
/// opening extends the display name, it *is* the row's full name - the
/// version in the harness's own words, never parsed out of an id. The
/// `default` row arrives on the wire as "Default (recommended)" and is
/// shortened to "Default" so Claude Code's picker and chips always read
/// "Default"; its description opens with the resolved model's name
/// ("Opus 5.5 · …") and never overwrites the default label. `resolvedModel`
/// rides along verbatim: the id a running session reports back, so the
/// console can match a resolved id to its row.
fn catalog_entry(entry: &Value) -> Option<openremote_harness::ModelDescriptor> {
    let value = entry.get("value").and_then(Value::as_str)?;
    let is_default = value == "default";
    let display = entry
        .get("displayName")
        .and_then(Value::as_str)
        .map(|name| {
            if name.trim().eq_ignore_ascii_case("default (recommended)") {
                "Default".to_string()
            } else {
                name.to_string()
            }
        });
    let versioned = if is_default {
        None
    } else {
        entry
            .get("description")
            .and_then(Value::as_str)
            .and_then(|d| d.split('·').next())
            .map(str::trim)
            .filter(|first| {
                display
                    .as_deref()
                    .is_some_and(|base| first.starts_with(base) && first.len() > base.len())
            })
            .map(String::from)
    };
    let efforts = entry
        .get("supportedEffortLevels")
        .and_then(Value::as_array)
        .map(|levels| {
            levels
                .iter()
                .filter_map(|l| l.as_str())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    Some(openremote_harness::ModelDescriptor {
        model: value.to_string(),
        display_name: versioned.or(display),
        resolved_model: entry
            .get("resolvedModel")
            .and_then(Value::as_str)
            .map(String::from),
        reasoning_efforts: efforts,
        is_default,
        // Claude's catalog has no cost line and no notice to show.
        detail: None,
        note: None,
    })
}

/// The argv after the executable - the SDK's documented order, plus
/// `--permission-prompt-tool stdio` so approvals reach us.
///
/// Every word a chat chooses (its model, its approval mode, its effort tier)
/// arrives as the value of a flag, so a value that is empty or dash-leading
/// would change what the command means instead of naming one. Refusing to
/// spawn is the honest answer: once the parser has read such a word there is
/// nothing downstream that can tell the harness it was meant as text.
fn build_argv(opts: &SpawnOptions) -> Result<Vec<std::ffi::OsString>, DriverError> {
    let mut argv: Vec<std::ffi::OsString> = vec![
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--input-format".into(),
        "stream-json".into(),
        "--permission-prompt-tool".into(),
        "stdio".into(),
        // The CLI echoes each message when it takes it up, which is how
        // the reader knows a result is not the last one (see `TurnGate`).
        "--replay-user-messages".into(),
    ];
    if let Some(model) = &opts.model {
        push_word(&mut argv, "--model", model)?;
    }
    if let Some(mode) = &opts.permission_mode {
        push_word(&mut argv, "--permission-mode", claude_permission_flag(mode))?;
    }
    if let Some(effort) = &opts.effort {
        push_word(&mut argv, "--effort", effort)?;
    }
    // Claude Code reads one `--settings`, so an account's are the start of it.
    let mut settings = opts
        .account
        .as_ref()
        .map(crate::account::settings)
        .unwrap_or_default();
    if opts.fast {
        // Claude's own headless fast-mode form: `--settings '{"fastMode":
        // true}'` (v2.1.205+). Not a model switch - the CLI keeps Opus and
        // only swaps the speed configuration.
        settings.insert("fastMode".into(), json!(true));
    }
    if let Some(hook) = &opts.tool_hook {
        // Added to the hooks of the user's own settings files, never in
        // their place.
        settings.insert("hooks".into(), tool_hooks(hook));
    }
    if !settings.is_empty() {
        argv.push("--settings".into());
        argv.push(Value::Object(settings).to_string().into());
    }
    if !opts.mcp_servers.is_empty() {
        // Claude's own wire: `--mcp-config` takes a JSON string, wrapper
        // key camelCase `mcpServers`, stdio entries (CLI reference +
        // MCP docs). Passed verbatim in argv - no shell, no quoting.
        let mut servers = serde_json::Map::new();
        for server in &opts.mcp_servers {
            servers.insert(
                server.id.clone(),
                json!({"type": "stdio", "command": server.command, "args": server.args}),
            );
        }
        let config = json!({ "mcpServers": servers });
        argv.push("--mcp-config".into());
        argv.push(
            serde_json::to_string(&config)
                .expect("mcp config serializes")
                .into(),
        );
    }
    for dir in &opts.plugin_dirs {
        // One flag per plugin rather than the folder that holds them all:
        // a plugin the user turned off sits in that folder too.
        argv.push("--plugin-dir".into());
        argv.push(dir.as_os_str().to_owned());
    }
    let mut allowed = opts.allowed_tools.clone();
    if opts.permission_mode.as_deref() == Some("plan+bypass_permissions") {
        // Keep native Plan, including ExitPlanMode. Shell and third-party tools
        // can write, so do not grant a blanket can_use_tool approval.
        allowed.extend(["Read", "Glob", "Grep", "WebFetch", "WebSearch"].map(String::from));
    }
    if !allowed.is_empty() {
        // The browser's read-only tools, in the MCP names the CLI enforces.
        // `--allowedTools` takes the comma-joined list; click, type,
        // evaluate and upload stay out, so they still ask.
        argv.push("--allowedTools".into());
        argv.push(allowed.join(",").into());
    }
    if let Some(id) = &opts.resume {
        // A chat whose harness never named a conversation carries an empty
        // ref. Passing it on builds `--resume=`, which the CLI reads as a
        // flag with no id and answers with a usage error that names
        // nothing; refusing here says what is actually missing.
        if id.trim().is_empty() {
            return Err(DriverError::Spawn(
                "this chat has no session to resume: the harness never reported one".to_string(),
            ));
        }
        argv.push(format!("--resume={id}").into());
        if opts.fork {
            argv.push("--fork-session".into());
        }
    }
    if opts.include_deltas {
        argv.push("--include-partial-messages".into());
    }
    if opts.prompt_suggestions {
        argv.push("--prompt-suggestions".into());
        argv.push("true".into());
    }
    Ok(argv)
}

/// The chat's tool hook in Claude Code's own settings shape. A command that
/// needs quoting goes as a program with its arguments: the shell Claude Code
/// picks differs between machines, and so does its quoting.
fn tool_hooks(hook: &openremote_harness::ToolHook) -> Value {
    let mut run = match hook.plain_line() {
        Some(line) => json!({"type": "command", "command": line}),
        None => json!({"type": "command", "command": hook.command, "args": hook.args}),
    };
    run["timeout"] = json!(openremote_harness::ToolHook::TIMEOUT_SECS);
    let every_tool = json!([{"matcher": "*", "hooks": [run]}]);
    json!({
        "PreToolUse": every_tool,
        "PostToolUse": every_tool,
        "PostToolUseFailure": every_tool,
    })
}

/// Translate OpenRemote's canonical permission mode ids into Claude Code's
/// `--permission-mode` CLI values while accepting legacy native words verbatim.
fn claude_permission_flag(mode: &str) -> &str {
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
    argv: &mut Vec<std::ffi::OsString>,
    flag: &str,
    value: &str,
) -> Result<(), DriverError> {
    openremote_core::validate_argv_word(value)
        .map_err(|why| DriverError::Spawn(format!("{flag} {value:?}: {why}")))?;
    argv.push(flag.into());
    argv.push(value.into());
    Ok(())
}

/// Turns Claude Code's running cost into what each turn cost.
///
/// Every result frame carries `total_cost_usd`, and in a process that stays
/// up across turns that figure is the total since the process started, not
/// the cost of the turn that just ended. Reported as it stands, a chat's
/// turns would add up to far more than was spent. A new process counts from
/// zero again, and so does a new meter.
#[derive(Default)]
struct CostMeter {
    reported: Option<f64>,
}

impl CostMeter {
    /// The cost of the turn a result frame ends, given the total it carries.
    /// `None` when the total did not move since the last frame: a frame
    /// that answers a settings command ends no paid work.
    fn turn(&mut self, total: f64) -> Option<f64> {
        let before = self.reported.replace(total);
        match before {
            None => Some(total),
            // A total below the last one is a count that began again.
            Some(before) if total < before => Some(total),
            Some(before) => {
                // Whole millionths of a dollar: the difference of two
                // decimal totals carries binary noise in its last digits.
                let spent = ((total - before) * 1e6).round() / 1e6;
                (spent > 0.0).then_some(spent)
            }
        }
    }
}

/// The commands `apply_settings` and `set_auto_compact` write, as the CLI names them on its
/// answer. An error the CLI words itself carries no command and still ends
/// its turn.
const SETTINGS_COMMANDS: [&str; 4] = ["model", "effort", "fast", "autocompact"];

/// Takes one settings command off the count of those still unanswered.
/// False when none was waiting.
fn answered_a_command(commands: &AtomicU64) -> bool {
    let mut waiting = commands.load(Ordering::SeqCst);
    while waiting > 0 {
        match commands.compare_exchange(waiting, waiting - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(now) => waiting = now,
        }
    }
    false
}

async fn read_stdout<R: tokio::io::AsyncBufRead + Unpin>(
    mut reader: openremote_harness::LineReader<R>,
    tx: mpsc::Sender<DriverEvent>,
    mut gate: TurnGate,
    commands: Arc<AtomicU64>,
    context_asks: ContextAsks,
    task_asks: TaskAsks,
    replies: mpsc::UnboundedSender<String>,
) {
    // The last assistant frame was the CLI's own answer to a command.
    let mut command_answer = false;
    let mut costs = CostMeter::default();
    let mut context = ContextMeter::default();
    // tool_use_id → name, learned from assistant tool_use blocks so later
    // tool_result frames can be named.
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    loop {
        // Bounded, lossy reads: an over-long line is
        // dropped and invalid UTF-8 decodes lossily, never a fatal break.
        let read = if let Some(patience) = gate.patience() {
            match tokio::time::timeout(patience, reader.next_line()).await {
                Ok(read) => read,
                Err(_) => {
                    if let Some(end) = gate.gave_up() {
                        if tx.send(end).await.is_err() {
                            return;
                        }
                    }
                    continue;
                }
            }
        } else {
            reader.next_line().await
        };
        let line = match read {
            Ok(None) => break,
            Ok(Some(line)) => line,
            Err(e) => {
                let _ = tx
                    .send(DriverEvent::Stderr {
                        line: format!("stdout read error: {e}"),
                    })
                    .await;
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let Some(frame) = frames::parse_frame(&line) else {
            continue;
        };
        // The agent speaks or acts with no turn open, and nobody asked it to.
        let own_work = match &frame {
            Frame::Assistant {
                parent_tool_use_id,
                local_command,
                ..
            } => parent_tool_use_id.is_none() && local_command.is_none(),
            Frame::TextDelta { subagent, .. } | Frame::ThinkingDelta { subagent, .. } => !subagent,
            _ => false,
        };
        if own_work && gate.went_on() && tx.send(DriverEvent::WentOn).await.is_err() {
            return;
        }
        let event = match frame {
            Frame::Init {
                session_id,
                model,
                permission_mode,
                slash_commands,
            } => {
                context.started(model.as_deref());
                gate.run_set_up();
                let permission_mode = permission_mode.map(|mode| {
                    openremote_core::model::normalize_canonical_permission(&mode)
                        .map(str::to_string)
                        .unwrap_or(mode)
                });
                if tx
                    .send(DriverEvent::Initialized {
                        session_ref: session_id,
                        model,
                        permission_mode,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
                // The names the chat can run now: the daemon compares them
                // with its cached command list.
                (!slash_commands.is_empty()).then_some(DriverEvent::CommandsListed {
                    names: slash_commands,
                })
            }
            Frame::Assistant {
                content,
                parent_tool_use_id,
                local_command,
                model,
                usage,
            } => {
                // A subagent's calls fill a conversation of their own, and
                // the CLI's answer to a command is no model call.
                if parent_tool_use_id.is_none() && local_command.is_none() {
                    context.answered(model.as_deref(), usage.as_ref());
                }
                command_answer = local_command
                    .as_deref()
                    .is_some_and(|command| SETTINGS_COMMANDS.contains(&command));
                let subagent = parent_tool_use_id.is_some();
                for text in frames::block_texts(&content) {
                    let said = DriverEvent::AssistantText { text }.of_subagent(subagent);
                    if tx.send(said).await.is_err() {
                        return;
                    }
                }
                // The model's own thinking blocks, when it shares them -
                // dim and collapsible in the console, never mixed into the
                // reply text.
                for text in frames::block_thinking(&content) {
                    let thought = DriverEvent::ReasoningText { text }.of_subagent(subagent);
                    if tx.send(thought).await.is_err() {
                        return;
                    }
                }
                for (tool_use_id, name, input) in frames::tool_use_blocks(&content) {
                    names.insert(tool_use_id.clone(), name.clone());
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
                continue;
            }
            Frame::UserToolResults {
                content,
                parent_tool_use_id,
            } => {
                for block in frames::tool_result_blocks(&content) {
                    let name = names.get(&block.tool_use_id).cloned().unwrap_or_default();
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
                continue;
            }
            Frame::TextDelta { text, subagent } => {
                Some(DriverEvent::TextDelta { text }.of_subagent(subagent))
            }
            Frame::ThinkingDelta { text, subagent } => {
                Some(DriverEvent::ReasoningDelta { text }.of_subagent(subagent))
            }
            Frame::CompactBoundary => {
                context.compacted();
                Some(DriverEvent::Compacted)
            }
            Frame::Retry { reason, wait_ms } => Some(DriverEvent::Retrying { reason, wait_ms }),
            Frame::Result {
                subtype,
                terminal_reason,
                is_error,
                usage,
                cost_usd,
                model_usage,
                error,
            } => {
                // The result of a settings command the daemon wrote: its
                // confirmation is in the transcript, and no turn ran, so
                // there is none to end and nothing to meter.
                if std::mem::take(&mut command_answer) && answered_a_command(&commands) {
                    gate.answered_a_command();
                    continue;
                }
                // The conversation's size is what the last model call saw;
                // this frame's usage adds up every call of the turn.
                if let Some(Reading { used, window }) =
                    context.turn_ended(usage.as_ref(), model_usage.as_ref())
                {
                    if tx
                        .send(DriverEvent::ContextUsed { used, window })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                // The turn's cost in USD: the frame's running total less
                // what earlier turns of this process already reported.
                if let Some(cost) = cost_usd.and_then(|total| costs.turn(total)) {
                    if tx
                        .send(DriverEvent::TurnCost { cost_usd: cost })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                // The turn's thinking tokens, verbatim - the SDK's own
                // `usage.output_tokens_details.thinking_tokens`.
                if let Some(thinking) = usage
                    .as_ref()
                    .and_then(|u| u.pointer("/output_tokens_details/thinking_tokens"))
                    .and_then(|t| t.as_u64())
                {
                    if tx
                        .send(DriverEvent::ThinkingTokens { tokens: thinking })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                let coarse = frames::run_outcome(&subtype, terminal_reason.as_deref(), is_error);
                let subtype = frames::outcome_word(subtype, terminal_reason, coarse);
                gate.run_ended(DriverEvent::TurnCompleted {
                    subtype,
                    coarse,
                    is_error,
                    error_message: error.filter(|_| coarse == TurnOutcome::Failed),
                })
            }
            Frame::ControlRequest {
                request_id,
                mut request,
            } => {
                let subtype = request
                    .get("subtype")
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .to_string();
                if subtype == "can_use_tool" {
                    // A subagent's request outlives the turn it was made in.
                    if request.get("agent_id").is_some_and(Value::is_string) {
                        request["openremote_from_subagent"] = json!(true);
                    }
                    if request.get("tool_name").and_then(Value::as_str) == Some("AskUserQuestion") {
                        request["openremote_question_v1"] = json!(true);
                        if request
                            .pointer("/input/questions")
                            .is_some_and(Value::is_array)
                        {
                            request["openremote_question_free_reply"] = json!(true);
                        }
                    }
                    Some(DriverEvent::ApprovalRequested {
                        approval: ApprovalRequest {
                            harness_ref: request_id,
                            spec: decision_spec(&request),
                            request,
                        },
                    })
                } else {
                    let _ = replies.send(unsupported_response(&request_id, &subtype));
                    None
                }
            }
            // An answer about the context, or the response to an interrupt,
            // where the result frame is the truth if a run was under way.
            Frame::ControlResponse { response } => {
                let unheard = response
                    .get("request_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.starts_with(UNHEARD));
                if unheard
                    || answer_context_ask(&context_asks, &response)
                    || answer_task_ask(&task_asks, &response)
                {
                    None
                } else {
                    gate.stopped()
                }
            }
            Frame::Other { kind, raw } => {
                // The echo of a message the CLI has just taken up.
                if kind == "user" && raw.get("isReplay").and_then(Value::as_bool) == Some(true) {
                    gate.took_one();
                }
                if raw.get("subtype").and_then(Value::as_str) == Some("background_tasks_changed") {
                    gate.background(raw.get("tasks"));
                }
                if let Some(report) = crate::tasks::report(&raw) {
                    if tx.send(DriverEvent::Task(report)).await.is_err() {
                        return;
                    }
                }
                // Its guess at the next message, a moment after the result.
                // It is no work, so it says nothing to the gate.
                if kind == "prompt_suggestion" {
                    raw.get("suggestion").and_then(Value::as_str).map(|text| {
                        DriverEvent::PromptSuggested {
                            text: text.to_string(),
                        }
                    })
                // The CLI no longer wants an answer it asked for.
                } else if kind == "control_cancel_request" {
                    raw.get("request_id").and_then(Value::as_str).map(|id| {
                        DriverEvent::DecisionClosed {
                            harness_ref: id.to_string(),
                        }
                    })
                } else {
                    None // keep_alive, hidden frames, future types
                }
            }
        };
        if let Some(event) = event {
            if tx.send(event).await.is_err() {
                return;
            }
        }
    }
    // A process that ended while a result was held ends the turn with it.
    if let Some(end) = gate.closed() {
        let _ = tx.send(end).await;
    }
    let _ = tx.send(DriverEvent::StdoutClosed).await;
}

async fn read_stderr(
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

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_harness::McpServer;
    use serde_json::json;

    #[test]
    fn argv_orders_flags_the_sdk_way_and_resume_is_equals_form() {
        let opts = SpawnOptions {
            effort: None,
            cwd: std::path::PathBuf::from("/w"),
            model: Some("sonnet".into()),
            permission_mode: Some("default".into()),
            resume: Some("abc; --dangerously-skip-permissions".into()),
            fork: false,
            include_deltas: true,
            fast: false,
            mcp_servers: Vec::new(),
            plugin_dirs: Vec::new(),
            endpoint: None,
            // The browser's tools ride the chat's MCP server: a chat with none allows
            // none. This test is about the argv shape, not the grants.
            allowed_tools: Vec::new(),
            state_dir: None,
            account: None,
            codex_plan_token: None,
            extra_env: Vec::new(),
            tool_hook: None,
            folder_limit: None,
            prompt_suggestions: false,
        };
        let argv = build_argv(&opts).expect("argv builds");
        let joined = argv
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.starts_with("--output-format stream-json --verbose --input-format stream-json")
        );
        assert!(joined.contains("--permission-prompt-tool stdio"));
        assert!(joined.contains("--model sonnet"));
        assert!(joined.contains("--permission-mode default"));
        // equals form: the id cannot smuggle a second flag
        assert!(argv.iter().any(|s| *s == std::ffi::OsStr::new("--resume=abc; --dangerously-skip-permissions")));
        assert!(joined.contains("--include-partial-messages"));
    }

    #[tokio::test]
    async fn a_version_that_cannot_be_read_is_said_rather_than_guessed() {
        // A CLI that will not start cannot name its version, and the
        // sentence must say so instead of inventing one. It still names
        // the harness, because the console shows one harness at a time and
        // needs to know whose catalog failed.
        let name = named_cli(&Resolution::Executable(std::path::PathBuf::from(
            "no-such-claude-cli-xyz",
        )))
        .await;
        assert_eq!(name, "claude (its version could not be read)");
    }

    #[tokio::test]
    async fn a_known_version_reaches_the_sentence_beside_the_harness_name() {
        // `cargo` stands in for a harness CLI here: it is the one program
        // the process doing the asking is guaranteed to have, and its
        // `--version` is a print-and-exit like the harnesses'. What this
        // pins is the join, a read version arriving in the sentence the
        // console shows rather than being dropped on the way.
        let name = named_cli(&Resolution::Executable(std::path::PathBuf::from(env!(
            "CARGO"
        ))))
        .await;
        assert!(name.starts_with("claude cargo "), "unexpected: {name}");
    }

    #[test]
    fn an_empty_resume_ref_is_refused_with_a_sentence_not_a_bare_flag() {
        // The daemon passes on whatever ref it recorded. A harness that
        // never named a conversation leaves an empty string, and
        // `--resume=` reaches the CLI as a flag with no id: its own usage
        // error names nothing a person can act on. Refusing here says what
        // is actually missing.
        for empty in [String::new(), "   ".to_string()] {
            let opts = SpawnOptions {
                cwd: std::path::PathBuf::from("/w"),
                resume: Some(empty),
                ..Default::default()
            };
            let err = build_argv(&opts).expect_err("an empty ref is refused");
            let text = err.to_string();
            assert!(
                text.contains("no session to resume"),
                "unexpected text: {text}"
            );
        }
    }

    #[test]
    fn a_dash_leading_word_is_refused_instead_of_riding_argv() {
        // The model slot is free text; the CLI's own bypass flag is a legal
        // model-shaped string, and as a separate argv word the parser would
        // read it as a flag rather than as a name.
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            model: Some("--dangerously-skip-permissions".into()),
            ..Default::default()
        };
        assert!(
            build_argv(&opts).is_err(),
            "a dash-leading model is refused, never passed"
        );
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            permission_mode: Some("-x".into()),
            ..Default::default()
        };
        assert!(build_argv(&opts).is_err());
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            effort: Some("--dangerously-skip-permissions".into()),
            ..Default::default()
        };
        assert!(build_argv(&opts).is_err());

        // And with honest words, the exploit string is nowhere in the argv.
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            model: Some("opus".into()),
            ..Default::default()
        };
        let argv = build_argv(&opts).expect("argv builds");
        assert!(!argv.iter().any(|word| {
            word.to_string_lossy()
                .contains("--dangerously-skip-permissions")
        }));
    }

    #[test]
    fn a_turns_cost_is_what_the_running_total_grew_by() {
        let mut costs = CostMeter::default();
        // Totals as a long-lived process reports them, turn after turn.
        assert_eq!(costs.turn(0.2832), Some(0.2832));
        assert_eq!(costs.turn(0.3580), Some(0.0748));
        assert_eq!(costs.turn(0.4279), Some(0.0699));
        // A frame that answers a settings command repeats the total.
        assert_eq!(costs.turn(0.4279), None);
        assert_eq!(costs.turn(0.4863), Some(0.0584));
        // A count that began again is taken as it stands.
        assert_eq!(costs.turn(0.0129), Some(0.0129));
        // A process that reports no spend still says so once.
        assert_eq!(CostMeter::default().turn(0.0), Some(0.0));
    }

    /// A real turn of four model calls (Claude Code 2.1.346), with its ids
    /// and paths replaced. Its result adds the four calls up to 162,002
    /// tokens; the last call saw 40,691.
    const FOUR_CALLS: &str = include_str!("fixtures/turn-of-four-calls.jsonl");

    /// Everything the reader reports for these stdout lines.
    async fn events_of(stdout: &str) -> Vec<DriverEvent> {
        let (tx, mut rx) = mpsc::channel(256);
        read_stdout(
            openremote_harness::LineReader::new(stdout.as_bytes()),
            tx,
            TurnGate::new(Arc::default(), Arc::default()),
            Arc::default(),
            ContextAsks::default(),
            TaskAsks::default(),
            mpsc::unbounded_channel().0,
        )
        .await;
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    }

    #[test]
    fn suggestions_are_asked_for_only_when_wanted() {
        let argv = |on| {
            let opts = SpawnOptions {
                prompt_suggestions: on,
                ..Default::default()
            };
            build_argv(&opts).expect("argv builds")
        };
        let flag = std::ffi::OsString::from("--prompt-suggestions");
        assert!(!argv(false).contains(&flag));
        let on = argv(true);
        let at = on.iter().position(|word| *word == flag).expect("the flag");
        assert_eq!(on[at + 1], "true");
    }

    /// The frames of Claude Code 2.1.357, in the order it sends them.
    #[tokio::test]
    async fn a_suggestion_follows_the_end_of_the_turn_and_opens_no_other() {
        let lines = [
            json!({"type": "result", "subtype": "success", "num_turns": 1}),
            json!({"type": "control_response", "response": {
                "subtype": "success", "request_id": format!("{UNHEARD}1")}}),
            json!({"type": "prompt_suggestion", "suggestion": "write these as unit tests",
                "uuid": "32e12819", "session_id": "cbb14292"}),
        ];
        let stdout: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let events = events_of(&stdout).await;
        let turn_end = events
            .iter()
            .position(|e| matches!(e, DriverEvent::TurnCompleted { .. }));
        let guess = events.iter().position(|e| {
            matches!(e, DriverEvent::PromptSuggested { text } if text == "write these as unit tests")
        });
        assert!(turn_end.is_some() && turn_end < guess, "{events:?}");
        assert!(!events.iter().any(|e| matches!(e, DriverEvent::WentOn)));
    }

    #[tokio::test]
    async fn a_usage_limit_or_a_lost_sign_in_is_a_failed_turn() {
        // Claude Code 2.1.346 with a key its server refused.
        let turn = json!({"type": "result", "subtype": "success", "is_error": true,
            "terminal_reason": "api_error", "num_turns": 1});
        let events = events_of(&format!("{turn}\n")).await;
        assert!(
            matches!(
                &events[0],
                DriverEvent::TurnCompleted { subtype, coarse: TurnOutcome::Failed, .. }
                    if subtype == "api_error"
            ),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn a_commands_reports_ride_beside_the_turn_and_an_agents_do_not() {
        let (events, _) = read(
            &[
                json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [
                    {"task_id": "b1", "task_type": "local_bash", "description": "Serve"},
                    {"task_id": "a1", "task_type": "local_agent", "description": "Look"}]}),
                json!({"type": "system", "subtype": "task_notification", "task_id": "b1",
                    "status": "failed"}),
            ],
            0,
        )
        .await;
        use openremote_harness::tasks::{TaskOutcome, TaskReport};
        let reports: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                DriverEvent::Task(report) => Some(report),
                _ => None,
            })
            .collect();
        assert!(
            matches!(
                reports.as_slice(),
                [TaskReport::Background(tasks), TaskReport::Ended { outcome: TaskOutcome::Failed, .. }]
                    if tasks.len() == 1 && tasks[0].id == "b1"
            ),
            "{reports:?}"
        );
    }

    #[test]
    fn an_answer_about_a_task_reaches_whoever_asked() {
        let asks = TaskAsks::default();
        let mut waits = Vec::new();
        for id in ["or-1", "or-2"] {
            let (tx, rx) = oneshot::channel();
            asks.lock().unwrap().insert(id.into(), tx);
            waits.push(rx);
        }
        let told = json!({"subtype": "success", "request_id": "or-1",
            "response": {"output": "ready", "total_bytes": 5}});
        let refused = json!({"subtype": "error", "request_id": "or-2", "error": "no such task"});
        assert!(answer_task_ask(&asks, &told));
        assert!(answer_task_ask(&asks, &refused));
        assert!(!answer_task_ask(&asks, &told), "answered once");
        assert_eq!(waits[0].try_recv().unwrap(), Ok("ready".to_string()));
        assert_eq!(
            waits[1].try_recv().unwrap(),
            Err("no such task".to_string())
        );
    }

    /// The reader's events and its own answers, with `commands` settings
    /// commands still unanswered.
    async fn read(lines: &[Value], commands: u64) -> (Vec<DriverEvent>, Vec<Value>) {
        let stdout: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let (tx, mut rx) = mpsc::channel(256);
        let (replies, mut said) = mpsc::unbounded_channel();
        read_stdout(
            openremote_harness::LineReader::new(stdout.as_bytes()),
            tx,
            TurnGate::new(Arc::default(), Arc::default()),
            Arc::new(AtomicU64::new(commands)),
            ContextAsks::default(),
            TaskAsks::default(),
            replies,
        )
        .await;
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        let mut answers = Vec::new();
        while let Some(line) = said.recv().await {
            answers.push(serde_json::from_str(&line).expect("an answer is JSON"));
        }
        (events, answers)
    }

    #[tokio::test]
    async fn the_answer_to_the_auto_compact_command_ends_no_turn() {
        let answer = |command: &str| {
            [
                json!({"type": "assistant", "parent_tool_use_id": null,
                    "local_command_run": {"command": command}, "message": {
                    "role": "assistant", "model": "<synthetic>", "content": []}}),
                json!({"type": "result", "subtype": "success", "num_turns": 0}),
            ]
        };
        // The size first, then an effort the user typed as a message: only
        // that one was a turn, and it ends.
        let lines = [answer("autocompact"), answer("effort")].concat();
        let (events, _) = read(&lines, 1).await;
        let ends = events
            .iter()
            .filter(|e| matches!(e, DriverEvent::TurnCompleted { .. }))
            .count();
        assert_eq!(ends, 1, "{events:?}");
    }

    #[tokio::test]
    async fn a_request_rma_cannot_serve_is_answered_all_the_same() {
        let ask = |id: &str, subtype: &str| json!({"type": "control_request", "request_id": id, "request": {"subtype": subtype}});
        let (events, answers) =
            read(&[ask("r1", "elicitation"), ask("r2", "something_new")], 0).await;
        assert!(
            matches!(events[..], [DriverEvent::StdoutClosed]),
            "{events:?}"
        );
        assert_eq!(answers[0]["response"]["request_id"], "r1");
        assert_eq!(answers[0]["response"]["response"]["action"], "decline");
        assert_eq!(answers[1]["response"]["request_id"], "r2");
        assert_eq!(answers[1]["response"]["subtype"], "error");
    }

    #[tokio::test]
    async fn a_background_agents_request_is_marked_and_can_be_taken_back() {
        let ask = |agent: Value| {
            json!({"type": "control_request", "request_id": "r1", "request": {
                "subtype": "can_use_tool", "tool_name": "Bash",
                "input": {"command": "mkdir sub"}, "agent_id": agent}})
        };
        let cancel = json!({"type": "control_cancel_request", "request_id": "r1"});
        let (events, _) = read(&[ask(json!("a02e90")), cancel, ask(json!(null))], 0).await;
        let marked = |event: &DriverEvent| match event {
            DriverEvent::ApprovalRequested { approval } => {
                approval.request["openremote_from_subagent"] == true
            }
            other => panic!("not a request: {other:?}"),
        };
        assert!(marked(&events[0]));
        assert!(
            matches!(&events[1], DriverEvent::DecisionClosed { harness_ref } if harness_ref == "r1")
        );
        assert!(!marked(&events[2]));
    }

    /// The context readings among them.
    async fn context_of(stdout: &str) -> Vec<(u64, Option<u64>)> {
        events_of(stdout)
            .await
            .into_iter()
            .filter_map(|event| match event {
                DriverEvent::ContextUsed { used, window } => Some((used, window)),
                _ => None,
            })
            .collect()
    }

    /// The captured turn with extra lines put in just before its result.
    fn four_calls_then(extra: &[Value]) -> String {
        let (calls, result) = FOUR_CALLS
            .trim_end()
            .rsplit_once('\n')
            .expect("the turn has a result");
        let extra: String = extra.iter().map(|line| format!("{line}\n")).collect();
        format!("{calls}\n{extra}{result}\n")
    }

    #[tokio::test]
    async fn context_is_what_the_last_model_call_saw_not_the_sum_of_the_turn() {
        assert_eq!(context_of(FOUR_CALLS).await, [(40_691, Some(1_000_000))]);
        // The reading still comes before the end of the turn it belongs to.
        let events = events_of(FOUR_CALLS).await;
        let at = |wanted: fn(&DriverEvent) -> bool| events.iter().position(wanted);
        assert!(
            at(|e| matches!(e, DriverEvent::ContextUsed { .. }))
                < at(|e| matches!(e, DriverEvent::TurnCompleted { .. }))
        );
    }

    #[tokio::test]
    async fn frames_that_are_not_the_chats_own_calls_leave_the_context_alone() {
        let turn = four_calls_then(&[
            // A subagent has a conversation of its own.
            json!({"type": "assistant", "parent_tool_use_id": "toolu_task", "message": {
                "role": "assistant", "model": "claude-haiku-5-5", "content": [],
                "usage": {"input_tokens": 9, "cache_read_input_tokens": 900_000}}}),
            // The CLI's own answers name no real call.
            json!({"type": "assistant", "parent_tool_use_id": null,
                "local_command_run": {"command": "context"}, "message": {
                "role": "assistant", "model": "<synthetic>", "content": [],
                "usage": {"input_tokens": 7}}}),
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {
                "role": "assistant", "model": "<synthetic>", "content": [],
                "usage": {"input_tokens": 0, "output_tokens": 0}}}),
            // One message comes as several frames, and not all carry usage.
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {
                "role": "assistant", "model": "claude-haiku-5-5", "content": []}}),
        ]);
        assert_eq!(context_of(&turn).await, [(40_691, Some(1_000_000))]);
    }

    #[tokio::test]
    async fn a_subagents_words_are_marked_as_not_the_chats_own() {
        let said = |parent: Value| {
            json!({"type": "assistant", "parent_tool_use_id": parent, "message": {
                "role": "assistant", "content": [
                    {"type": "text", "text": "Done."},
                    {"type": "thinking", "thinking": "Hm."}]}})
        };
        let events = events_of(&format!("{}\n{}\n", said(json!("task")), said(json!(null)))).await;
        assert!(
            matches!(
                events.as_slice(),
                [
                    DriverEvent::OfSubagent(text),
                    DriverEvent::OfSubagent(thought),
                    DriverEvent::AssistantText { .. },
                    DriverEvent::ReasoningText { .. },
                    ..
                ] if text.is_words() && thought.is_words()
            ),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn a_turn_whose_calls_named_no_usage_falls_back_to_its_result() {
        let turn = [
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {
                "role": "assistant", "model": "claude-haiku-5-5", "content": []}}),
            json!({"type": "result", "subtype": "success",
                "usage": {"input_tokens": 10, "cache_read_input_tokens": 2}}),
        ]
        .map(|line| line.to_string())
        .join("\n");
        assert_eq!(context_of(&turn).await, [(12, None)]);
        // And one turn's reading is never carried into the next.
        let both = format!("{FOUR_CALLS}{turn}\n");
        assert_eq!(
            context_of(&both).await,
            [(40_691, Some(1_000_000)), (12, None)]
        );
    }

    #[tokio::test]
    async fn a_compaction_makes_the_readings_before_it_stale() {
        let boundary = json!({"type": "system", "subtype": "compact_boundary",
            "compact_metadata": {"trigger": "auto", "pre_tokens": 40_691}});
        // Nothing has been read since: the old figure is wrong now, and the
        // result's sum was never right.
        assert!(
            context_of(&four_calls_then(std::slice::from_ref(&boundary)))
                .await
                .is_empty()
        );
        let after = json!({"type": "assistant", "parent_tool_use_id": null, "message": {
            "role": "assistant", "model": "claude-haiku-5-5", "content": [],
            "usage": {"input_tokens": 2, "cache_read_input_tokens": 9_000}}});
        assert_eq!(
            context_of(&four_calls_then(&[boundary, after])).await,
            [(9_002, Some(1_000_000))]
        );
    }

    #[test]
    fn canonical_permission_modes_translate_to_claude_cli_flags() {
        for (canonical, expected_flag) in [
            ("manual", "default"),
            ("accept_edits", "acceptEdits"),
            ("plan", "plan"),
            ("plan+bypass_permissions", "plan"),
            ("auto", "auto"),
            ("bypass_permissions", "bypassPermissions"),
        ] {
            let opts = SpawnOptions {
                cwd: std::path::PathBuf::from("/w"),
                permission_mode: Some(canonical.into()),
                ..Default::default()
            };
            let argv: Vec<String> = build_argv(&opts)
                .expect("argv builds")
                .into_iter()
                .map(|w| w.to_string_lossy().into_owned())
                .collect();
            let pos = argv
                .iter()
                .position(|w| w == "--permission-mode")
                .expect("--permission-mode flag");
            assert_eq!(argv[pos + 1], expected_flag, "{canonical} -> {argv:?}");
            if canonical == "plan+bypass_permissions" {
                let tools = argv.iter().position(|w| w == "--allowedTools").unwrap();
                assert_eq!(argv[tools + 1], "Read,Glob,Grep,WebFetch,WebSearch");
            }
        }
    }

    #[test]
    fn fast_mode_rides_claudes_own_settings_flag() {
        let mut opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            ..Default::default()
        };
        let argv = build_argv(&opts).expect("argv builds");
        assert!(
            !argv
                .iter()
                .any(|s| *s == std::ffi::OsStr::new("--settings"))
        );

        opts.fast = true;
        let argv = build_argv(&opts).expect("argv builds");
        let settings = argv
            .iter()
            .position(|s| *s == std::ffi::OsStr::new("--settings"))
            .expect("fast mode passes --settings");
        assert_eq!(argv[settings + 1].to_string_lossy(), r#"{"fastMode":true}"#);
    }

    #[test]
    fn an_added_account_is_the_only_way_in_and_the_existing_sign_in_is_left_alone() {
        let mut opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            fast: true,
            extra_env: vec![("ANTHROPIC_API_KEY".into(), "made-up".into())],
            ..Default::default()
        };
        // None when the variable is not touched, Some(None) when it is removed.
        let set = |opts: &SpawnOptions, name: &str| {
            let mut command = Command::new("claude");
            set_environment(&mut command, opts).unwrap();
            let mut env = command.as_std().get_envs();
            env.find(|(key, _)| *key == name)
                .map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
        };
        let settings = |opts: &SpawnOptions| -> Value {
            let argv = build_argv(opts).unwrap();
            let mut flags = argv.iter().enumerate();
            let (at, _) = flags.find(|(_, word)| *word == "--settings").unwrap();
            assert!(flags.all(|(_, word)| word != "--settings"), "only one");
            serde_json::from_str(&argv[at + 1].to_string_lossy()).unwrap()
        };
        assert_eq!(
            set(&opts, "ANTHROPIC_API_KEY"),
            Some(Some("made-up".into()))
        );
        for name in ["CLAUDE_CONFIG_DIR", "ANTHROPIC_CONFIG_DIR"] {
            assert_eq!(set(&opts, name), None, "{name}");
        }
        assert_eq!(settings(&opts), json!({"fastMode": true}));

        opts.account = Some(openremote_harness::AccountLaunch {
            env: vec![("CLAUDE_CONFIG_DIR".into(), "/accounts/one".into())],
            remove_env: crate::account::unset_env()
                .into_iter()
                .map(String::from)
                .collect(),
            ..Default::default()
        });
        assert_eq!(set(&opts, "ANTHROPIC_API_KEY"), Some(None));
        assert_eq!(set(&opts, "CLAUDE_CODE_USE_BEDROCK"), Some(None));
        assert_eq!(
            set(&opts, "CLAUDE_CONFIG_DIR"),
            Some(Some("/accounts/one".into()))
        );
        let passed = settings(&opts);
        assert_eq!(passed["fastMode"], true);
        assert_eq!(passed["apiKeyHelper"], "");
        assert_eq!(passed["env"]["ANTHROPIC_AUTH_TOKEN"], "");
        assert_eq!(passed["env"]["CLAUDE_CONFIG_DIR"], "/accounts/one");
    }

    #[test]
    fn plugins_ride_claudes_own_mcp_config_flag() {
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            mcp_servers: vec![McpServer {
                id: "github".into(),
                command: "npx".into(),
                args: vec!["-y".into(), "@modelcontextprotocol/server-github".into()],
            }],
            ..Default::default()
        };
        let argv = build_argv(&opts).expect("argv builds");
        let flag = argv
            .iter()
            .position(|s| *s == std::ffi::OsStr::new("--mcp-config"))
            .expect("plugins pass --mcp-config");
        let config: Value =
            serde_json::from_str(&argv[flag + 1].to_string_lossy()).expect("config is JSON");
        // Claude's own shape: camelCase wrapper, stdio entry.
        assert_eq!(
            config["mcpServers"]["github"],
            json!({"type": "stdio", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"]})
        );

        // No plugins, no flag.
        let plain = build_argv(&SpawnOptions::default()).expect("argv builds");
        assert!(
            !plain
                .iter()
                .any(|s| *s == std::ffi::OsStr::new("--mcp-config"))
        );
    }

    #[test]
    fn each_installed_plugin_rides_its_own_plugin_dir_flag() {
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            plugin_dirs: vec!["/data/plugins/local/toy".into(), "/data/plugins/x/y".into()],
            ..Default::default()
        };
        let argv: Vec<String> = build_argv(&opts)
            .expect("argv builds")
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let joined = argv.join(" ");
        assert!(
            joined.contains("--plugin-dir /data/plugins/local/toy --plugin-dir /data/plugins/x/y"),
            "{joined}"
        );
        let plain = build_argv(&SpawnOptions::default()).expect("argv builds");
        assert!(
            !plain
                .iter()
                .any(|s| *s == std::ffi::OsStr::new("--plugin-dir"))
        );
    }

    #[test]
    fn question_answers_speak_the_sdk_wire() {
        // The SDK's question answer (agent-sdk/user-input): the original
        // input rides along, `answers` keyed by the question's own text,
        // the chosen label as the value. The option ids ARE the labels
        // (`decision_spec` mints them), so a single choice maps straight.
        let input = json!({"questions": [{"question": "Which DB?", "options": [
            {"label": "Postgres"}, {"label": "SQLite"}
        ]}]});
        let updated = question_updated_input(&input, "Postgres");
        assert_eq!(updated["questions"][0]["question"], "Which DB?");
        assert_eq!(updated["answers"]["Which DB?"], "Postgres");

        // Multiple selections arrive as the labels joined with ", " - the
        // SDK's own accepted form - and go back as its array form.
        let updated = question_updated_input(&input, "Postgres, SQLite");
        assert_eq!(
            updated["answers"]["Which DB?"],
            json!(["Postgres", "SQLite"])
        );

        // A label that itself contains ", " is never split: its segments
        // are not offered labels, so the choice passes through verbatim.
        let input = json!({"questions": [{"question": "Sure?", "options": [
            {"label": "Yes, please"}, {"label": "No"}
        ]}]});
        let updated = question_updated_input(&input, "Yes, please");
        assert_eq!(updated["answers"]["Sure?"], "Yes, please");

        // A hostile shape (no questions object) degrades to the original
        // fields with no answers key - never a panic, never a denial.
        let updated = question_updated_input(&json!({"other": true}), "Postgres");
        assert!(updated.get("answers").is_none());
        assert_eq!(updated["other"], true);
    }

    /// What Claude Code 2.1.346 really asks for `mkdir sub`: its suggested
    /// rule comes with a folder and a permission mode nobody here chose.
    fn asks_with_suggestions() -> Value {
        json!({
            "subtype": "can_use_tool",
            "tool_name": "Bash",
            "input": {"command": "mkdir sub"},
            "permission_suggestions": [
                {"type": "addRules", "behavior": "allow", "destination": "localSettings",
                 "rules": [{"toolName": "Bash", "ruleContent": "mkdir sub *"}]},
                {"type": "addDirectories", "directories": ["/work"], "destination": "session"},
                {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
            ]
        })
    }

    #[test]
    fn an_approval_is_answered_once_or_for_the_chat() {
        let asked = asks_with_suggestions();
        let body = |choice: &str, request: &Value| {
            let line: Value = serde_json::from_str(&approval_response("r1", choice, request))
                .expect("the answer is JSON");
            assert_eq!(line["type"], "control_response");
            assert_eq!(line["response"]["subtype"], "success");
            assert_eq!(line["response"]["request_id"], "r1");
            line["response"]["response"].clone()
        };
        let once = json!({"behavior": "allow", "updatedInput": {"command": "mkdir sub"}});
        assert_eq!(body("allow", &asked), once);
        let mut for_the_chat = once.clone();
        for_the_chat["updatedPermissions"] = json!([{
            "type": "addRules",
            "rules": [{"toolName": "Bash", "ruleContent": "mkdir sub *"}],
            "behavior": "allow",
            "destination": "session"
        }]);
        assert_eq!(body("always", &asked), for_the_chat);
        // With no rule to grant, it allows this one call.
        let plain = json!({"tool_name": "Bash", "input": {"command": "mkdir sub"}});
        assert_eq!(body("always", &plain), once);
        assert_eq!(body("deny", &asked)["behavior"], "deny");
        assert_eq!(body("anything else", &asked)["behavior"], "deny");
    }

    #[test]
    fn approval_specs_use_claudes_own_words() {
        let spec = decision_spec(&json!({
            "subtype": "can_use_tool",
            "tool_name": "Bash",
            "input": {"command": "cargo test", "description": "run tests"}
        }));
        assert_eq!(spec.kind, DecisionKind::Approval);
        assert_eq!(
            spec.options
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            ["allow", "deny"]
        );
        assert_eq!(spec.summary.as_deref(), Some("cargo test"));

        // With rules to grant, the chat-wide choice sits between the two.
        let spec = decision_spec(&asks_with_suggestions());
        assert_eq!(
            spec.options
                .iter()
                .map(|o| (o.id.as_str(), o.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("allow", "Allow"),
                ("always", "Allow for this chat"),
                ("deny", "Deny")
            ]
        );

        let spec = decision_spec(&json!({
            "subtype": "can_use_tool",
            "tool_name": "AskUserQuestion",
            "input": {"questions": [{"question": "Which DB?", "options": [
                {"label": "Postgres"}, {"label": "SQLite"}
            ]}]}
        }));
        assert_eq!(spec.kind, DecisionKind::Question);
        assert_eq!(
            spec.options
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            ["Postgres", "SQLite"]
        );
        assert_eq!(spec.summary.as_deref(), Some("Which DB?"));
    }

    #[test]
    fn the_default_alias_marks_the_recommended_row() {
        // The picker's own recommended row, observed on the wire: the
        // alias `default` plus the id it resolves to. The array carries no
        // explicit default flag, so the alias is the marker. Claude's wire
        // label "Default (recommended)" is shortened to "Default", and the
        // resolved id rides its own field.
        let descriptor = catalog_entry(&json!({
            "value": "default",
            "resolvedModel": "claude-opus-5-5",
            "displayName": "Default (recommended)",
            "description": "Opus 5.5 · Best for everyday, complex tasks",
            "supportedEffortLevels": ["low", "high"]
        }))
        .expect("the default row maps");
        assert!(descriptor.is_default);
        assert_eq!(descriptor.model, "default");
        assert_eq!(descriptor.display_name.as_deref(), Some("Default"));
        assert_eq!(
            descriptor.resolved_model.as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(descriptor.reasoning_efforts, ["low", "high"]);

        // Even if the description opens with "Default ...", the default
        // alias stays "Default" rather than expanding back out.
        let with_default_desc = catalog_entry(&json!({
            "value": "default",
            "displayName": "Default (Recommended)",
            "description": "Default (recommended) · Best for everyday tasks"
        }))
        .expect("the default row with default-prefixed description maps");
        assert_eq!(with_default_desc.display_name.as_deref(), Some("Default"));
    }

    #[test]
    fn a_named_model_is_not_the_default() {
        let descriptor = catalog_entry(&json!({"value": "opus", "displayName": "Opus"}))
            .expect("a named row maps");
        assert!(!descriptor.is_default);
        assert_eq!(descriptor.model, "opus");
        assert_eq!(descriptor.display_name.as_deref(), Some("Opus"));
        assert_eq!(descriptor.resolved_model, None);
    }

    #[test]
    fn the_description_opening_versions_the_row_name() {
        // The version, in the harness's own words: the description's
        // opening "Opus 5.5" extends the display name "Opus", so it
        // becomes the row's full name. Never parsed out of the id.
        let descriptor = catalog_entry(&json!({
            "value": "opus",
            "resolvedModel": "claude-opus-5-5",
            "displayName": "Opus",
            "description": "Opus 5.5 · Best for everyday, complex tasks"
        }))
        .expect("a versioned row maps");
        assert_eq!(descriptor.display_name.as_deref(), Some("Opus 5.5"));
        assert_eq!(
            descriptor.resolved_model.as_deref(),
            Some("claude-opus-5-5")
        );
    }

    #[test]
    fn a_description_whose_opening_is_not_the_name_is_ignored() {
        // A marketing sentence that happens to open the description
        // ("Fast and capable · …") is not the row's name - only an
        // opening that extends the display name is.
        let descriptor = catalog_entry(&json!({
            "value": "grok-opus",
            "displayName": "Opus",
            "description": "Fast and capable · the newest tier"
        }))
        .expect("the row maps");
        assert_eq!(descriptor.display_name.as_deref(), Some("Opus"));
    }

    #[test]
    fn a_row_without_a_pick_word_is_skipped() {
        assert!(catalog_entry(&json!({"displayName": "Opus"})).is_none());
    }

    #[test]
    fn the_catalog_rides_nested_on_the_current_wire() {
        // The handshake's answer, observed on the wire: request_id on the
        // response body, the payload under its own `response` key. Reading
        // `models` off the body directly yields nothing - the catalog would
        // come back empty and the console would hide the model slot.
        let body = json!({
            "subtype": "success",
            "request_id": "or-models",
            "response": {"models": [
                {"value": "default", "displayName": "Default (recommended)"},
                {"value": "opus", "displayName": "Opus"}
            ]}
        });
        let list = catalog_list(&body).expect("the nested catalog is found");
        assert_eq!(list.len(), 2);
        assert!(catalog_entry(&list[0]).expect("row maps").is_default);
    }

    #[test]
    fn an_older_flat_catalog_is_still_honored() {
        let body = json!({
            "subtype": "success",
            "request_id": "or-models",
            "models": [{"value": "opus", "displayName": "Opus"}]
        });
        let list = catalog_list(&body).expect("the flat catalog is found");
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn browser_reads_ride_allowed_tools_and_absent_means_none() {
        let opts = SpawnOptions {
            cwd: std::path::PathBuf::from("/w"),
            allowed_tools: vec![
                "mcp__openremote__browser_tabs".into(),
                "mcp__openremote__browser_snapshot".into(),
            ],
            ..Default::default()
        };
        let argv: Vec<String> = build_argv(&opts)
            .expect("argv builds")
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let at = argv
            .iter()
            .position(|s| s == "--allowedTools")
            .expect("the read tools pass --allowedTools");
        assert_eq!(
            argv[at + 1],
            "mcp__openremote__browser_tabs,mcp__openremote__browser_snapshot"
        );

        let plain = build_argv(&SpawnOptions::default()).expect("argv builds");
        assert!(
            !plain
                .iter()
                .any(|s| *s == std::ffi::OsStr::new("--allowedTools"))
        );
    }
}
