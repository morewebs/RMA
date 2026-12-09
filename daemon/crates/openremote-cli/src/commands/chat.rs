//! Chat / session management, race-free send+wait, streaming SSE tail, queue,
//! snapshots/fork/revert, workspace queries, and pending approval/question
//! resolution.

use std::io::Write;

use clap::Subcommand;
use serde_json::{Value, json};

use crate::client::{ClientError, SendMode, SseEvent};
use crate::config::{ENV_CHAT_ID, ENV_RMA_CHAT_ID};
use crate::format::{
    CommandOutput, OutputFormat, extract_primary_id, read_arg_or_stdin, render_table,
    truncate_chars,
};
use crate::resolve::{resolve_chat_id, resolve_project_id};

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

#[derive(Subcommand, Debug, Clone)]
pub enum ChatCommand {
    /// List local and synced chats.
    List {
        /// Filter by status (starting, working, waiting, idle, stopped, failed).
        #[arg(long)]
        status: Option<String>,
        /// Filter by harness / app id (e.g. claude, codex, opencode).
        #[arg(long, alias = "harness")]
        app: Option<String>,
        /// Maximum chats to return.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Inspect one chat's metadata.
    Get {
        /// Chat UUID, prefix, or title (falls back to RMA_CHAT_ID / OPENREMOTE_CHAT_ID).
        chat_id: Option<String>,
    },
    /// Read a chat's recent messages, tool events, and pending approvals.
    Read {
        /// Chat UUID, prefix, or title.
        chat_id: Option<String>,
        /// Read incrementally starting from this 0-based event sequence number.
        #[arg(long)]
        from_seq: Option<u64>,
        /// Maximum trailing events to return (default 50).
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Include raw event objects instead of summarized messages only.
        #[arg(long)]
        raw: bool,
    },
    /// Create a new chat (optionally sending an initial prompt and waiting for its reply).
    New {
        /// App / harness ID (e.g. claude, codex, grok, pi, opencode, agy, or an ACP id).
        #[arg(long, alias = "harness")]
        app: String,
        /// Absolute workspace directory path.
        #[arg(long, alias = "cwd")]
        workspace: Option<String>,
        /// Model override.
        #[arg(long)]
        model: Option<String>,
        /// Reasoning effort override.
        #[arg(long)]
        effort: Option<String>,
        /// Harness permission mode override.
        #[arg(long)]
        permission_mode: Option<String>,
        /// Bind the new chat to a local RMA Bot ID.
        #[arg(long)]
        bot_id: Option<String>,
        /// Custom model endpoint ID.
        #[arg(long)]
        endpoint_id: Option<String>,
        /// Managed App account ID.
        #[arg(long)]
        app_account_id: Option<String>,
        /// Enable fast mode.
        #[arg(long)]
        fast: bool,
        /// Sync this chat to OpenRemote Cloud.
        #[arg(long)]
        synced: bool,
        /// Optional initial title.
        #[arg(long)]
        title: Option<String>,
        /// Optional first prompt to send immediately (pass '-' to read from stdin).
        #[arg(long)]
        prompt: Option<String>,
        /// Wait up to N seconds for the initial prompt to settle or ask for approval.
        #[arg(long)]
        wait: Option<u64>,
    },
    /// Send a prompt to an existing chat (supports --mode queue|steer and --wait <secs>).
    Send {
        /// Chat UUID, prefix, or title (omit if setting --chat or RMA_CHAT_ID).
        #[arg(long, alias = "id")]
        chat: Option<String>,
        /// Delivery mode: prompt (default), queue, or steer.
        #[arg(long, value_enum, default_value_t = SendMode::Prompt)]
        mode: SendMode,
        /// Additional chats to @-mention so the agent can read them.
        #[arg(long = "mention")]
        mentioned_chats: Vec<String>,
        /// Dismiss pending questions while delivering this message.
        #[arg(long)]
        dismiss_questions: bool,
        /// Wait up to N seconds for the turn to settle or hit an approval prompt.
        #[arg(long)]
        wait: Option<u64>,
        /// Positional args: either `<message>` (with --chat or RMA_CHAT_ID) or `<chat_id> <message>`. Pass '-' for stdin.
        #[arg(required = true)]
        args: Vec<String>,
    },
    /// Manage queued follow-up messages for a chat.
    Queue {
        #[command(subcommand)]
        action: QueueCommand,
    },
    /// Steer a message directly into a running turn.
    Steer {
        #[arg(long, alias = "id")]
        chat: Option<String>,
        #[arg(long)]
        dismiss_questions: bool,
        #[arg(required = true)]
        args: Vec<String>,
    },
    /// Interrupt the currently running turn without stopping the harness process.
    Interrupt { chat_id: Option<String> },
    /// Stop a chat's harness process.
    Stop { chat_id: Option<String> },
    /// Resume a stopped chat.
    Resume { chat_id: Option<String> },
    /// Optimistically wake an idle-sleeping local chat.
    Wake { chat_id: Option<String> },
    /// Run a non-mutating native transcript recovery preflight check.
    Recovery { chat_id: Option<String> },
    /// Rename a chat.
    Rename {
        #[arg(long, alias = "id")]
        chat: Option<String>,
        #[arg(required = true)]
        args: Vec<String>,
    },
    /// Move a chat to another registered project folder (or omit project to detach).
    Workspace {
        chat_id: String,
        project: Option<String>,
    },
    /// Update model, effort, permission mode, or fast mode on an existing chat.
    Settings {
        chat_id: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        permission_mode: Option<String>,
        #[arg(long)]
        fast: Option<bool>,
    },
    /// Assign or clear a custom model endpoint on a chat.
    Endpoint {
        chat_id: String,
        endpoint_id: Option<String>,
    },
    /// Enable or disable Cloud sync for a chat.
    Sync {
        chat_id: String,
        #[arg(long)]
        disable: bool,
    },
    /// Delete a synced chat (stops it and broadcasts a tombstone).
    Delete { chat_id: String },
    /// Stream live Server-Sent Events from a chat.
    Tail {
        chat_id: Option<String>,
        /// Replay events strictly after this sequence number.
        #[arg(long)]
        after: Option<u64>,
        /// Stop after N events.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Wait for an active turn to settle or raise a pending approval/question.
    Wait {
        chat_id: Option<String>,
        #[arg(long)]
        after: Option<u64>,
        /// Maximum seconds to wait (default 60).
        #[arg(long, default_value_t = 60)]
        timeout: u64,
    },
    /// List per-turn shadow git snapshots for a local chat.
    Snapshots { chat_id: Option<String> },
    /// Fork a local chat before a given message ID.
    Fork {
        chat_id: Option<String>,
        #[arg(long, alias = "before-message")]
        before: String,
        /// Keep the target message in the forked chat (default is exclusive).
        #[arg(long)]
        inclusive: bool,
    },
    /// Revert a chat's workspace files (and optionally rewind conversation) to a turn snapshot.
    Revert {
        chat_id: Option<String>,
        #[arg(long)]
        turn: String,
        /// Revert mode: files_only (default) or files_and_rewind.
        #[arg(long, default_value = "files_only")]
        mode: String,
        /// Overwrite locally modified files since that turn.
        #[arg(long)]
        force: bool,
    },
    /// Stop all child agent workers under a team lead chat.
    TeamStop { chat_id: Option<String> },
    /// Browse directories on the target machine (`/fs/dirs`).
    FsDirs { path: Option<String> },
    /// Search workspace files for @-mentions (`/files`).
    Files {
        #[arg(long)]
        dir: String,
        #[arg(long)]
        query: Option<String>,
    },
    /// List slash commands available for a harness/directory (`/commands`).
    Commands {
        #[arg(long, alias = "app")]
        harness: Option<String>,
        #[arg(long)]
        dir: Option<String>,
    },
    /// Inspect git branch / worktree status for one or more directories (`/git/places`).
    GitPlaces {
        #[arg(required = true)]
        dirs: Vec<String>,
    },
}

#[derive(Subcommand, Debug, Clone)]
pub enum QueueCommand {
    /// Queue a message behind the active turn.
    Add { chat_id: String, text: String },
    /// Resume a paused queue.
    Resume { chat_id: Option<String> },
    /// Remove a queued item by ID.
    Remove { chat_id: String, item_id: String },
    /// Promote a queued item to steer the running turn.
    Steer { chat_id: String, item_id: String },
}

#[derive(Subcommand, Debug, Clone)]
pub enum ApprovalCommand {
    /// List pending tool approvals and agent questions (for one chat or across all chats).
    List {
        /// Optional chat UUID, prefix, or title.
        #[arg(long)]
        chat: Option<String>,
        /// Include already-resolved decisions too.
        #[arg(long)]
        all: bool,
    },
    /// Answer a pending approval or agent question.
    Answer {
        /// Decision UUID from `approval list` or `chat read`.
        decision_id: String,
        /// Option ID for an approval decision (e.g. allow, allow_always, deny).
        #[arg(long)]
        choice: Option<String>,
        /// Free-text answer for a question decision (pass '-' for stdin).
        #[arg(long)]
        text: Option<String>,
        /// Structured multi-question answers as JSON array of string arrays.
        #[arg(long)]
        answers_json: Option<String>,
        /// Skip a question decision.
        #[arg(long)]
        skip: bool,
    },
}

impl ChatCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List { .. }
            | Self::Get { .. }
            | Self::Read { .. }
            | Self::Recovery { .. }
            | Self::Tail { .. }
            | Self::Wait { .. }
            | Self::Snapshots { .. }
            | Self::FsDirs { .. }
            | Self::Files { .. }
            | Self::Commands { .. }
            | Self::GitPlaces { .. } => AccessKind::Read,
            Self::New { .. } | Self::Send { .. } | Self::Queue { .. } | Self::Steer { .. } => {
                AccessKind::Write
            }
            Self::Interrupt { .. }
            | Self::Stop { .. }
            | Self::Resume { .. }
            | Self::Wake { .. }
            | Self::Rename { .. }
            | Self::Workspace { .. }
            | Self::Settings { .. }
            | Self::Endpoint { .. }
            | Self::Sync { .. }
            | Self::Delete { .. }
            | Self::Fork { .. }
            | Self::Revert { .. }
            | Self::TeamStop { .. } => AccessKind::Control,
        };
        let target_chat = match self {
            Self::Get { chat_id }
            | Self::Read { chat_id, .. }
            | Self::Interrupt { chat_id }
            | Self::Stop { chat_id }
            | Self::Resume { chat_id }
            | Self::Wake { chat_id }
            | Self::Recovery { chat_id }
            | Self::Settings { chat_id, .. }
            | Self::Tail { chat_id, .. }
            | Self::Wait { chat_id, .. }
            | Self::Snapshots { chat_id }
            | Self::Fork { chat_id, .. }
            | Self::Revert { chat_id, .. }
            | Self::TeamStop { chat_id } => chat_id.clone(),
            Self::Send { chat, args, .. }
            | Self::Steer { chat, args, .. }
            | Self::Rename { chat, args } => chat
                .clone()
                .or_else(|| (args.len() >= 2).then(|| args[0].clone())),
            Self::Workspace { chat_id, .. }
            | Self::Endpoint { chat_id, .. }
            | Self::Sync { chat_id, .. }
            | Self::Delete { chat_id } => Some(chat_id.clone()),
            Self::Queue { action } => match action {
                QueueCommand::Add { chat_id, .. }
                | QueueCommand::Remove { chat_id, .. }
                | QueueCommand::Steer { chat_id, .. } => Some(chat_id.clone()),
                QueueCommand::Resume { chat_id } => chat_id.clone(),
            },
            _ => None,
        };
        CommandMeta::new(Domain::Chats, access).with_chat(target_chat)
    }
}

impl ApprovalCommand {
    pub fn meta(&self) -> CommandMeta {
        match self {
            Self::List { chat, .. } => {
                CommandMeta::new(Domain::Approvals, AccessKind::Read).with_chat(chat.clone())
            }
            Self::Answer { .. } => CommandMeta::new(Domain::Approvals, AccessKind::Approval),
        }
    }
}

fn chat_selector_or_env(explicit: Option<String>, ctx: &ExecContext) -> Result<String, ExecError> {
    explicit
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| ctx.env.get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID]))
        .ok_or_else(|| {
            ExecError::Usage(format!(
                "chat id required: pass <chat_id> or set {ENV_RMA_CHAT_ID} / {ENV_CHAT_ID}"
            ))
        })
}

fn split_chat_and_text(
    chat_flag: Option<String>,
    mut args: Vec<String>,
    cmd_name: &str,
) -> Result<(Option<String>, String), ExecError> {
    match (chat_flag.is_some(), args.len()) {
        (true, 1) => Ok((chat_flag, args.remove(0))),
        (false, 1) => Ok((None, args.remove(0))),
        (false, 2) => {
            let cid = args.remove(0);
            let msg = args.remove(0);
            Ok((Some(cid), msg))
        }
        _ => Err(ExecError::Usage(format!(
            "{cmd_name} expects [<chat_id>] <text> (or --chat <id> <text>)"
        ))),
    }
}

pub async fn run_chat(
    cmd: ChatCommand,
    ctx: &ExecContext,
    stdout: &mut dyn Write,
) -> Result<Option<CommandOutput>, ExecError> {
    match cmd {
        ChatCommand::List { status, app, limit } => {
            let val = ctx.client.list_chats().await?;
            let mut items: Vec<Value> = val.as_array().cloned().unwrap_or_default();
            if let Some(st) = status.as_deref() {
                items.retain(|r| {
                    r.get("status")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.eq_ignore_ascii_case(st))
                });
            }
            if let Some(a) = app.as_deref() {
                items.retain(|r| {
                    r.get("harness")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.eq_ignore_ascii_case(a))
                });
            }
            if let Some(lim) = limit {
                items.truncate(lim);
            }
            let rows: Vec<Vec<String>> = items
                .iter()
                .map(|row| {
                    vec![
                        row.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        row.get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        row.get("harness")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        truncate_chars(row.get("title").and_then(Value::as_str).unwrap_or(""), 60),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "STATUS", "APP", "TITLE"], &rows, ctx.is_tty);
            let quiet = items
                .iter()
                .filter_map(|r| r.get("id").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            Ok(Some(
                CommandOutput::new(Value::Array(items))
                    .with_human(human)
                    .with_quiet(quiet),
            ))
        }
        ChatCommand::Get { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx.client.get_chat(&id).await?;
            let status = val.get("status").and_then(Value::as_str).unwrap_or("-");
            let app = val.get("harness").and_then(Value::as_str).unwrap_or("-");
            let title = val.get("title").and_then(Value::as_str).unwrap_or("");
            let ws = val.get("workspace").and_then(Value::as_str).unwrap_or("-");
            let human = format!("{id}\t{status}\t{app}\t{ws}\t{title}");
            Ok(Some(
                CommandOutput::new(val).with_human(human).with_quiet(id),
            ))
        }
        ChatCommand::Read {
            chat_id,
            from_seq,
            limit,
            raw,
        } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let hist = ctx
                .client
                .read_chat_history(&id, from_seq, Some(limit.clamp(1, 2000)))
                .await?;
            let events = hist
                .get("events")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut lines = Vec::new();
            let title = hist
                .pointer("/session/title")
                .and_then(Value::as_str)
                .unwrap_or("");
            let status = hist
                .pointer("/session/status")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            lines.push(format!("chat {id} [{status}] {title}"));
            for ev in &events {
                if let Some(line) = summarize_event(ev) {
                    lines.push(line);
                }
            }
            if let Some(decs) = hist.get("decisions").and_then(Value::as_array) {
                let pending: Vec<&Value> = decs
                    .iter()
                    .filter(|d| d.get("state").and_then(Value::as_str) == Some("pending"))
                    .collect();
                if !pending.is_empty() {
                    lines.push(format!("--- {} pending decision(s) ---", pending.len()));
                    for d in pending {
                        let did = d.get("id").and_then(Value::as_str).unwrap_or("-");
                        let summary = d
                            .get("summary")
                            .or_else(|| d.get("tool"))
                            .and_then(Value::as_str)
                            .unwrap_or("pending");
                        lines.push(format!("  decision {did}: {summary}"));
                    }
                }
            }
            let payload = if raw {
                hist
            } else {
                let messages = condense_messages(&events);
                json!({
                    "session": hist.get("session").cloned().unwrap_or(Value::Null),
                    "head": hist.get("head").cloned().unwrap_or(json!(0)),
                    "messages": messages,
                    "pending_decisions": hist
                        .get("decisions")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter(|d| d.get("state").and_then(Value::as_str) == Some("pending"))
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                })
            };
            Ok(Some(
                CommandOutput::new(payload).with_human(lines.join("\n")),
            ))
        }
        ChatCommand::New {
            app,
            workspace,
            model,
            effort,
            permission_mode,
            bot_id,
            endpoint_id,
            app_account_id,
            fast,
            synced,
            title,
            prompt,
            wait,
        } => {
            let mut body = json!({
                "harness": app,
                "fast": fast,
                "synced": synced,
            });
            if let Some(ws) = workspace {
                body["workspace"] = Value::String(ws);
            }
            if let Some(m) = model {
                body["model"] = Value::String(m);
            }
            if let Some(e) = effort {
                body["effort"] = Value::String(e);
            }
            if let Some(p) = permission_mode {
                body["permission_mode"] = Value::String(p);
            }
            if let Some(b) = bot_id {
                body["bot_id"] = Value::String(b);
            }
            if let Some(ep) = endpoint_id {
                body["endpoint_id"] = Value::String(ep);
            }
            if let Some(acc) = app_account_id {
                body["app_account_id"] = Value::String(acc);
            }
            if let Some(req_id) = ctx.request_id.as_deref() {
                body["request_id"] = Value::String(req_id.to_string());
            }

            let created = ctx.client.create_chat(body).await?;
            let id = extract_primary_id(&created).ok_or_else(|| {
                ExecError::Client(ClientError::Protocol {
                    method: "POST".to_string(),
                    path: "/sessions".to_string(),
                    reason: "daemon response missing session id".to_string(),
                })
            })?;

            if let Some(t) = title {
                let _ = ctx.client.rename_chat(&id, &t, None).await;
            }

            let mut final_val = created.clone();
            let mut human = id.clone();

            if let Some(raw_prompt) = prompt {
                let text = read_arg_or_stdin(&raw_prompt).map_err(ExecError::Usage)?;
                if let Some(wait_secs) = wait {
                    let (sent, turn) = ctx
                        .client
                        .send_and_wait(&id, &text, SendMode::Prompt, &[], false, None, wait_secs)
                        .await?;
                    if !turn.reply.is_empty() {
                        human = format!("{id}\n\n{}", turn.reply);
                    }
                    final_val = json!({
                        "session": created,
                        "prompt": sent,
                        "wait": turn.to_json(),
                    });
                } else {
                    let sent = ctx.client.send_prompt(&id, &text).await?;
                    final_val = json!({ "session": created, "prompt": sent });
                }
            }

            Ok(Some(
                CommandOutput::new(final_val)
                    .with_human(human)
                    .with_quiet(id),
            ))
        }
        ChatCommand::Send {
            chat,
            mode,
            mentioned_chats,
            dismiss_questions,
            wait,
            args,
        } => {
            let (explicit_chat, raw_text) = split_chat_and_text(chat, args, "chat send")?;
            let text = read_arg_or_stdin(&raw_text).map_err(ExecError::Usage)?;
            if text.is_empty() {
                return Err(ExecError::Usage(
                    "chat send message must not be empty".into(),
                ));
            }
            let sel = chat_selector_or_env(explicit_chat, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;

            if let Some(wait_secs) = wait {
                let (sent, turn) = ctx
                    .client
                    .send_and_wait(
                        &id,
                        &text,
                        mode,
                        &mentioned_chats,
                        dismiss_questions,
                        ctx.request_id.as_deref(),
                        wait_secs,
                    )
                    .await?;
                let mut human = if !turn.reply.is_empty() {
                    turn.reply.clone()
                } else {
                    format!("{} ({})", id, turn.status)
                };
                if !turn.pending_decisions.is_empty() {
                    human.push_str(&format!(
                        "\n[{} pending approval(s)/question(s) — run `rma-cli approval list --chat {id}`]",
                        turn.pending_decisions.len()
                    ));
                }
                Ok(Some(
                    CommandOutput::new(json!({
                        "sent": sent,
                        "wait": turn.to_json(),
                    }))
                    .with_human(human)
                    .with_quiet(turn.reply),
                ))
            } else {
                let val = ctx
                    .client
                    .send_message(
                        &id,
                        &text,
                        mode,
                        &mentioned_chats,
                        dismiss_questions,
                        ctx.request_id.as_deref(),
                    )
                    .await?;
                Ok(Some(
                    CommandOutput::new(val)
                        .with_human(format!("sent ({}) to {id}", mode.as_str()))
                        .with_quiet(id),
                ))
            }
        }
        ChatCommand::Queue { action } => match action {
            QueueCommand::Add { chat_id, text } => {
                let id = resolve_chat_id(&ctx.client, &chat_id).await?;
                let msg = read_arg_or_stdin(&text).map_err(ExecError::Usage)?;
                let val = ctx
                    .client
                    .send_message(
                        &id,
                        &msg,
                        SendMode::Queue,
                        &[],
                        false,
                        ctx.request_id.as_deref(),
                    )
                    .await?;
                Ok(Some(
                    CommandOutput::new(val).with_human(format!("queued message on {id}")),
                ))
            }
            QueueCommand::Resume { chat_id } => {
                let sel = chat_selector_or_env(chat_id, ctx)?;
                let id = resolve_chat_id(&ctx.client, &sel).await?;
                let val = ctx
                    .client
                    .queue_resume(&id, ctx.request_id.as_deref())
                    .await?;
                Ok(Some(
                    CommandOutput::new(val).with_human(format!("resumed queue on {id}")),
                ))
            }
            QueueCommand::Remove { chat_id, item_id } => {
                let id = resolve_chat_id(&ctx.client, &chat_id).await?;
                let val = ctx
                    .client
                    .queue_remove(&id, &item_id, ctx.request_id.as_deref())
                    .await?;
                Ok(Some(
                    CommandOutput::new(val).with_human(format!("removed queue item {item_id}")),
                ))
            }
            QueueCommand::Steer { chat_id, item_id } => {
                let id = resolve_chat_id(&ctx.client, &chat_id).await?;
                let val = ctx
                    .client
                    .queue_steer(&id, &item_id, ctx.request_id.as_deref())
                    .await?;
                Ok(Some(
                    CommandOutput::new(val).with_human(format!("steered queue item {item_id}")),
                ))
            }
        },
        ChatCommand::Steer {
            chat,
            dismiss_questions,
            args,
        } => {
            let (explicit_chat, raw_text) = split_chat_and_text(chat, args, "chat steer")?;
            let text = read_arg_or_stdin(&raw_text).map_err(ExecError::Usage)?;
            let sel = chat_selector_or_env(explicit_chat, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .send_message(
                    &id,
                    &text,
                    SendMode::Steer,
                    &[],
                    dismiss_questions,
                    ctx.request_id.as_deref(),
                )
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("steered {id}")),
            ))
        }
        ChatCommand::Interrupt { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .interrupt_chat(&id, ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("interrupted {id}")),
            ))
        }
        ChatCommand::Stop { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .stop_chat_with_id(&id, ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("stopped {id}")),
            ))
        }
        ChatCommand::Resume { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .resume_chat(&id, ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("resumed {id}")),
            ))
        }
        ChatCommand::Wake { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx.client.wake_chat(&id).await?;
            let state = val
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("ok")
                .to_string();
            Ok(Some(
                CommandOutput::new(val).with_human(format!("{id}\t{state}")),
            ))
        }
        ChatCommand::Recovery { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx.client.chat_recovery(&id).await?;
            let status = val
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("-")
                .to_string();
            let action = val
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("-")
                .to_string();
            Ok(Some(
                CommandOutput::new(val).with_human(format!("{id}\t{status}\t{action}")),
            ))
        }
        ChatCommand::Rename { chat, args } => {
            let (explicit_chat, title) = split_chat_and_text(chat, args, "chat rename")?;
            let sel = chat_selector_or_env(explicit_chat, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .rename_chat(&id, &title, ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("renamed {id} -> {title}")),
            ))
        }
        ChatCommand::Workspace { chat_id, project } => {
            let id = resolve_chat_id(&ctx.client, &chat_id).await?;
            let project_id = match project {
                Some(p) => Some(resolve_project_id(&ctx.client, &p).await?),
                None => None,
            };
            let val = ctx
                .client
                .set_chat_workspace(&id, project_id.as_deref(), ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("updated workspace for {id}")),
            ))
        }
        ChatCommand::Settings {
            chat_id,
            model,
            effort,
            permission_mode,
            fast,
        } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let mut patch = serde_json::Map::new();
            if let Some(m) = model {
                patch.insert("model".into(), Value::String(m));
            }
            if let Some(e) = effort {
                patch.insert("effort".into(), Value::String(e));
            }
            if let Some(p) = permission_mode {
                patch.insert("permission_mode".into(), Value::String(p));
            }
            if let Some(f) = fast {
                patch.insert("fast".into(), Value::Bool(f));
            }
            if patch.is_empty() {
                return Err(ExecError::Usage(
                    "provide at least one of --model, --effort, --permission-mode, or --fast"
                        .into(),
                ));
            }
            let val = ctx
                .client
                .set_chat_settings(&id, Value::Object(patch), ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("updated settings for {id}")),
            ))
        }
        ChatCommand::Endpoint {
            chat_id,
            endpoint_id,
        } => {
            let id = resolve_chat_id(&ctx.client, &chat_id).await?;
            let val = ctx
                .client
                .set_chat_endpoint(&id, endpoint_id.as_deref(), ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("updated model endpoint for {id}")),
            ))
        }
        ChatCommand::Sync { chat_id, disable } => {
            let id = resolve_chat_id(&ctx.client, &chat_id).await?;
            let val = ctx
                .client
                .set_chat_sync(&id, !disable, ctx.request_id.as_deref())
                .await?;
            let state = if disable { "private" } else { "synced" };
            Ok(Some(
                CommandOutput::new(val).with_human(format!("{id} is now {state}")),
            ))
        }
        ChatCommand::Delete { chat_id } => {
            let id = resolve_chat_id(&ctx.client, &chat_id).await?;
            let val = ctx.client.delete_chat(&id).await?;
            Ok(Some(
                CommandOutput::new(json!({ "deleted": id, "response": val }))
                    .with_human(format!("deleted {id}"))
                    .with_quiet(id),
            ))
        }
        ChatCommand::Tail {
            chat_id,
            after,
            limit,
        } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let json_stream = matches!(ctx.output_format, OutputFormat::Json | OutputFormat::Jsonl);
            ctx.client
                .stream_chat_events(&id, after, limit, |ev| {
                    render_sse_event(stdout, ev, json_stream);
                    Ok(())
                })
                .await?;
            Ok(None)
        }
        ChatCommand::Wait {
            chat_id,
            after,
            timeout,
        } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let turn = ctx.client.wait_for_turn(&id, after, timeout).await?;
            let human = if !turn.reply.is_empty() {
                turn.reply.clone()
            } else {
                format!("{id}\t{}\tsettled={}", turn.status, turn.settled)
            };
            Ok(Some(
                CommandOutput::new(turn.to_json())
                    .with_human(human)
                    .with_quiet(turn.status),
            ))
        }
        ChatCommand::Snapshots { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx.client.list_snapshots(&id).await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| {
                    vec![
                        s.get("turn_id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        s.get("pre_turn_tree_sha")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .chars()
                            .take(12)
                            .collect(),
                        s.get("post_turn_tree_sha")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .chars()
                            .take(12)
                            .collect(),
                    ]
                })
                .collect();
            let human = render_table(&["TURN", "PRE_TREE", "POST_TREE"], &rows, ctx.is_tty);
            Ok(Some(CommandOutput::new(val).with_human(human)))
        }
        ChatCommand::Fork {
            chat_id,
            before,
            inclusive,
        } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .fork_chat_with_id(&id, &before, !inclusive, ctx.request_id.as_deref())
                .await?;
            let new_id = extract_primary_id(&val).unwrap_or_default();
            Ok(Some(
                CommandOutput::new(val)
                    .with_human(new_id.clone())
                    .with_quiet(new_id),
            ))
        }
        ChatCommand::Revert {
            chat_id,
            turn,
            mode,
            force,
        } => {
            if !matches!(mode.as_str(), "files_only" | "files_and_rewind") {
                return Err(ExecError::Usage(format!(
                    "--mode must be 'files_only' or 'files_and_rewind' (got '{mode}')"
                )));
            }
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx
                .client
                .revert_turn_with_id(&id, &turn, &mode, force, ctx.request_id.as_deref())
                .await?;
            Ok(Some(
                CommandOutput::new(val).with_human(format!("reverted {id} turn {turn} ({mode})")),
            ))
        }
        ChatCommand::TeamStop { chat_id } => {
            let sel = chat_selector_or_env(chat_id, ctx)?;
            let id = resolve_chat_id(&ctx.client, &sel).await?;
            let val = ctx.client.stop_chat_team(&id).await?;
            let stopped = val.get("stopped").and_then(Value::as_u64).unwrap_or(0);
            Ok(Some(CommandOutput::new(val).with_human(format!(
                "stopped {stopped} worker(s) under {id}"
            ))))
        }
        ChatCommand::FsDirs { path } => {
            let val = ctx.client.fs_dirs(path.as_deref()).await?;
            Ok(Some(CommandOutput::new(val)))
        }
        ChatCommand::Files { dir, query } => {
            let val = ctx.client.list_files(&dir, query.as_deref()).await?;
            Ok(Some(CommandOutput::new(val)))
        }
        ChatCommand::Commands { harness, dir } => {
            let val = ctx
                .client
                .list_commands(harness.as_deref(), dir.as_deref())
                .await?;
            Ok(Some(CommandOutput::new(val)))
        }
        ChatCommand::GitPlaces { dirs } => {
            let val = ctx.client.git_places(&dirs).await?;
            Ok(Some(CommandOutput::new(val)))
        }
    }
}

pub async fn run_approval(
    cmd: ApprovalCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        ApprovalCommand::List { chat, all } => {
            let chat_ids: Vec<String> = if let Some(sel) = chat {
                vec![resolve_chat_id(&ctx.client, &sel).await?]
            } else {
                let sessions = ctx.client.list_chats().await?;
                sessions
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|s| {
                        all || matches!(
                            s.get("status").and_then(Value::as_str),
                            Some("waiting" | "working" | "starting")
                        )
                    })
                    .filter_map(|s| s.get("id").and_then(Value::as_str).map(String::from))
                    .collect()
            };

            let mut collected = Vec::new();
            for cid in chat_ids {
                if let Ok(decs) = ctx.client.list_decisions(&cid).await {
                    for mut d in decs.as_array().cloned().unwrap_or_default() {
                        let is_pending = d.get("state").and_then(Value::as_str) == Some("pending");
                        if all || is_pending {
                            if let Some(obj) = d.as_object_mut() {
                                obj.entry("session_id".to_string())
                                    .or_insert_with(|| Value::String(cid.clone()));
                            }
                            collected.push(d);
                        }
                    }
                }
            }
            let rows: Vec<Vec<String>> = collected
                .iter()
                .map(|d| {
                    vec![
                        d.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        d.get("session_id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .chars()
                            .take(8)
                            .collect(),
                        d.get("state")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        truncate_chars(
                            d.get("summary")
                                .or_else(|| d.get("tool"))
                                .and_then(Value::as_str)
                                .unwrap_or("-"),
                            60,
                        ),
                    ]
                })
                .collect();
            let human = if rows.is_empty() {
                "no pending approvals".to_string()
            } else {
                render_table(
                    &["DECISION_ID", "CHAT", "STATE", "SUMMARY"],
                    &rows,
                    ctx.is_tty,
                )
            };
            Ok(CommandOutput::new(json!({ "decisions": collected })).with_human(human))
        }
        ApprovalCommand::Answer {
            decision_id,
            choice,
            text,
            answers_json,
            skip,
        } => {
            let count = usize::from(choice.is_some())
                + usize::from(text.is_some())
                + usize::from(answers_json.is_some())
                + usize::from(skip);
            if count != 1 {
                return Err(ExecError::Usage(
                    "provide exactly one of --choice, --text, --answers-json, or --skip".into(),
                ));
            }
            let reply = if skip {
                Some(json!({ "kind": "skip" }))
            } else if let Some(raw_text) = text {
                let body_text = read_arg_or_stdin(&raw_text).map_err(ExecError::Usage)?;
                Some(json!({ "kind": "text", "text": body_text }))
            } else if let Some(raw_answers) = answers_json {
                let parsed: Vec<Vec<String>> = serde_json::from_str(&raw_answers).map_err(|e| {
                    ExecError::Usage(format!(
                        "--answers-json must be a JSON array of string arrays: {e}"
                    ))
                })?;
                Some(json!({ "kind": "answers", "answers": parsed }))
            } else {
                None
            };
            let val = ctx
                .client
                .answer_decision(
                    &decision_id,
                    choice.as_deref(),
                    reply,
                    ctx.request_id.as_deref(),
                )
                .await?;
            Ok(CommandOutput::new(val)
                .with_human(format!("answered decision {decision_id}"))
                .with_quiet(decision_id))
        }
    }
}

fn summarize_event(ev: &Value) -> Option<String> {
    let seq = ev
        .get("seq")
        .and_then(Value::as_u64)
        .map(|n| format!("#{n} "))
        .unwrap_or_default();
    let kind = ev
        .pointer("/payload/type")
        .and_then(Value::as_str)
        .unwrap_or("event");
    let text = ev
        .pointer("/payload/text")
        .or_else(|| ev.pointer("/payload/delta"))
        .or_else(|| ev.pointer("/payload/status"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if text.is_empty() {
        Some(format!("{seq}[{kind}]"))
    } else {
        Some(format!("{seq}[{kind}] {}", truncate_chars(text, 200)))
    }
}

/// Condense streaming delta events into readable message objects while keeping
/// user messages, assistant replies, and tool call summaries intact.
fn condense_messages(events: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut assistant_buf = String::new();
    let mut assistant_start_seq: Option<u64> = None;

    let flush_assistant = |buf: &mut String, seq: &mut Option<u64>, dest: &mut Vec<Value>| {
        if !buf.is_empty() {
            dest.push(json!({
                "role": "assistant",
                "seq": seq.take(),
                "text": std::mem::take(buf),
            }));
        }
    };

    for ev in events {
        let seq = ev.get("seq").and_then(Value::as_u64);
        let kind = ev
            .pointer("/payload/type")
            .and_then(Value::as_str)
            .unwrap_or("");
        match kind {
            "assistant_delta" | "delta" | "text_delta" => {
                if assistant_start_seq.is_none() {
                    assistant_start_seq = seq;
                }
                if let Some(t) = ev
                    .pointer("/payload/text")
                    .or_else(|| ev.pointer("/payload/delta"))
                    .and_then(Value::as_str)
                {
                    assistant_buf.push_str(t);
                }
            }
            "assistant_message" => {
                flush_assistant(&mut assistant_buf, &mut assistant_start_seq, &mut out);
                out.push(json!({
                    "role": "assistant",
                    "seq": seq,
                    "text": ev.pointer("/payload/text").and_then(Value::as_str).unwrap_or(""),
                }));
            }
            "user_message" | "prompt" => {
                flush_assistant(&mut assistant_buf, &mut assistant_start_seq, &mut out);
                out.push(json!({
                    "role": "user",
                    "seq": seq,
                    "text": ev.pointer("/payload/text").and_then(Value::as_str).unwrap_or(""),
                }));
            }
            "tool_start" | "tool_use" | "tool_result" | "error" => {
                flush_assistant(&mut assistant_buf, &mut assistant_start_seq, &mut out);
                out.push(json!({
                    "role": kind,
                    "seq": seq,
                    "payload": ev.get("payload").cloned().unwrap_or(Value::Null),
                }));
            }
            _ => {}
        }
    }
    flush_assistant(&mut assistant_buf, &mut assistant_start_seq, &mut out);
    out
}

fn render_sse_event(stdout: &mut dyn Write, ev: &SseEvent, json_mode: bool) {
    if json_mode {
        let line = match &ev.data {
            Some(parsed) => parsed.to_string(),
            None => json!({
                "id": ev.id,
                "event": ev.event,
                "data": ev.raw_data,
            })
            .to_string(),
        };
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
        return;
    }
    if let Some(parsed) = &ev.data {
        let seq = parsed
            .get("seq")
            .and_then(Value::as_u64)
            .map(|n| format!("#{n} "))
            .unwrap_or_default();
        let kind = parsed
            .pointer("/payload/type")
            .and_then(Value::as_str)
            .or(ev.event.as_deref())
            .unwrap_or("event");
        let text = parsed
            .pointer("/payload/text")
            .or_else(|| parsed.pointer("/payload/delta"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if text.is_empty() {
            let _ = writeln!(stdout, "{seq}[{kind}]");
        } else {
            let _ = writeln!(stdout, "{seq}[{kind}] {text}");
        }
    } else {
        let _ = writeln!(stdout, "{}", ev.raw_data);
    }
    let _ = stdout.flush();
}
