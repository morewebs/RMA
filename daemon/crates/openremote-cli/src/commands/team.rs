//! Cross-harness agent team orchestration (`rma-cli team` / `rma-cli agents`)
//! backed by the daemon's parent-scoped `/sessions/{id}/agents/call` route
//! and `/agents/settings`.

use std::collections::HashSet;

use clap::Subcommand;
use serde_json::{Value, json};

use crate::config::{ENV_CHAT_ID, ENV_RMA_CHAT_ID, ENV_TEAM_DEPTH};
use crate::format::{CommandOutput, OutputFormat, load_json_input, read_arg_or_stdin};
use crate::resolve::resolve_chat_id;

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

pub const TEAM_SKILL_MD: &str = include_str!("../../../../../docs/skills/rma-team/SKILL.md");

#[derive(Subcommand, Debug, Clone)]
pub enum TeamCommand {
    /// Inspect agent team limits & settings (`/agents/settings`).
    #[command(visible_alias = "settings")]
    SettingsGet,
    /// Update agent team settings from JSON.
    SettingsSet {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// List the Apps a worker can run on (pass an App id for its models and efforts).
    /// Needs no chat: without one the answer is read from the App list and the team settings.
    Harnesses {
        /// App id (e.g. claude, codex, opencode).
        harness: Option<String>,
        /// Ask as this chat (defaults to RMA_CHAT_ID / OPENREMOTE_CHAT_ID).
        #[arg(long)]
        chat: Option<String>,
    },
    /// Spawn a child worker on any installed harness (supports isolated git worktrees & --wait).
    Spawn {
        /// Target harness id (e.g. claude, codex, opencode, pi, grok, agy, muse).
        #[arg(long, alias = "app")]
        harness: String,
        /// Task brief for the worker (pass '-' to read from stdin).
        #[arg(long)]
        brief: String,
        /// Optional short title (<= 60 chars).
        #[arg(long)]
        title: Option<String>,
        /// Optional model override.
        #[arg(long)]
        model: Option<String>,
        /// Optional reasoning effort override.
        #[arg(long)]
        effort: Option<String>,
        /// Workspace isolation: "inherit" (shared folder) or "worktree" (isolated git worktree).
        #[arg(long)]
        workspace: Option<String>,
        /// Custom git branch name when using --workspace worktree.
        #[arg(long)]
        branch: Option<String>,
        /// Base git ref or branch when using --workspace worktree.
        #[arg(long)]
        base_branch: Option<String>,
        /// Caller-supplied idempotency key so retries never double-spawn.
        #[arg(long)]
        start_id: Option<String>,
        /// The machine it starts on, by name or id (see `team machines`). This one when left out.
        #[arg(long)]
        machine: Option<String>,
        /// Wait up to N seconds for the worker's report after spawning (the
        /// longest is as for `team wait`); run `team wait` to keep waiting.
        #[arg(long)]
        wait: Option<u64>,
        /// Lead chat id (defaults to RMA_CHAT_ID / OPENREMOTE_CHAT_ID).
        #[arg(long)]
        chat: Option<String>,
    },
    /// List team members (lead, siblings when allowed, and workers).
    /// JSON output adds the chat, its lead and its workers as fields.
    List {
        #[arg(long)]
        chat: Option<String>,
    },
    /// Read what a worker did: its newest message, or the ones asked for.
    Read {
        agent: String,
        /// This many messages, whole (0: all that fit).
        #[arg(long)]
        tail: Option<usize>,
        /// The messages before this number, as the last read gave it.
        #[arg(long)]
        before: Option<usize>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Inspect git status and diff for a worker. A long diff comes in pages.
    Diff {
        agent: String,
        /// The changed files and their counts only.
        #[arg(long)]
        stat: bool,
        /// Only this file or folder.
        #[arg(long)]
        path: Option<String>,
        /// Which page of a long diff (from 1).
        #[arg(long)]
        page: Option<usize>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Wait for one or all workers to report or settle.
    Wait {
        #[arg(long)]
        agent: Option<String>,
        /// Wait mode: "any" (first report) or "all" (all targeted workers settle).
        #[arg(long, default_value = "any")]
        mode: String,
        /// Timeout in seconds (default 30). The longest is 240 for a chat on
        /// Codex, 110 on Claude Code and 40 on other Apps.
        #[arg(long, default_value_t = 30)]
        timeout: u64,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Send a follow-up or steering message to a worker or permitted sibling.
    Message {
        agent: String,
        /// Message text (pass '-' to read from stdin).
        text: String,
        /// Steer immediately into a running turn instead of queuing.
        #[arg(long)]
        steer: bool,
        /// Queue it and release the worker's held queue (held after an
        /// interrupt, a stop or a failed turn), so what waits there runs.
        #[arg(long, conflicts_with = "steer")]
        release: bool,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Send a mid-turn progress or blocker note to your lead chat.
    Report {
        /// Note text (pass '-' to read from stdin).
        text: String,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Interrupt a busy worker's current turn while keeping its session alive.
    Interrupt {
        agent: String,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Resume a stopped or failed worker session.
    Resume {
        agent: String,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Stop all workers under a lead chat, or one worker with --agent <id>.
    Stop {
        chat_id: Option<String>,
        /// Stop a single child worker instead of the whole team.
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Stop all running workers under the current lead chat.
    StopAll {
        #[arg(long)]
        chat: Option<String>,
    },
    /// Remove a finished worker's isolated git worktree directory (keeps its branch).
    /// An idle worker is stopped first. Uncommitted work is kept unless --force.
    Clean {
        agent: String,
        /// Discard the worktree's uncommitted changes.
        #[arg(long)]
        force: bool,
        #[arg(long)]
        chat: Option<String>,
    },
    /// List machines visible for team orchestration.
    Machines {
        #[arg(long)]
        chat: Option<String>,
    },
    /// Print the compact cross-harness orchestration SKILL.md.
    Skill,
}

impl TeamCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::SettingsGet
            | Self::Harnesses { .. }
            | Self::List { .. }
            | Self::Read { .. }
            | Self::Diff { .. }
            | Self::Wait { .. }
            | Self::Machines { .. }
            | Self::Skill => AccessKind::Read,
            Self::SettingsSet { .. }
            | Self::Spawn { .. }
            | Self::Message { .. }
            | Self::Report { .. }
            | Self::Clean { .. } => AccessKind::Write,
            Self::Interrupt { .. }
            | Self::Resume { .. }
            | Self::Stop { .. }
            | Self::StopAll { .. } => AccessKind::Control,
        };
        CommandMeta::new(Domain::Teams, access)
    }
}

/// The chat a team command is for: the one named, else the one this
/// process runs in.
fn chat_selector(explicit: Option<String>, ctx: &ExecContext) -> Option<String> {
    explicit
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| ctx.env.get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID]))
}

fn chat_selector_or_env(explicit: Option<String>, ctx: &ExecContext) -> Result<String, ExecError> {
    chat_selector(explicit, ctx).ok_or_else(|| {
        ExecError::Usage(format!(
            "chat id required: pass --chat <id> or set {ENV_RMA_CHAT_ID} / {ENV_CHAT_ID}"
        ))
    })
}

async fn resolve_team_chat(
    explicit: Option<String>,
    ctx: &ExecContext,
) -> Result<String, ExecError> {
    let selector = chat_selector_or_env(explicit, ctx)?;
    let id = resolve_chat_id(&ctx.client, &selector).await?;
    refuse_another_chat(ctx, &id)?;
    Ok(id)
}

/// The chat this process runs in, when it runs in one: the daemon sets the
/// team depth and the chat id in a chat's own processes only.
fn own_chat(ctx: &ExecContext) -> Option<String> {
    ctx.env.get_first(&[ENV_TEAM_DEPTH])?;
    ctx.env.get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID])
}

/// An agent's team commands act for its own chat only. Naming another chat
/// would act from that chat's place in the team: past this one's depth and
/// limits, and on chats outside its reach. A person or a script at a
/// terminal may name any chat.
///
/// This keeps an agent from doing so by mistake; it is not a boundary
/// against one that means to, which can reach the daemon by other means.
fn refuse_another_chat(ctx: &ExecContext, id: &str) -> Result<(), ExecError> {
    match own_chat(ctx) {
        Some(own) if !own.eq_ignore_ascii_case(id) => Err(ExecError::Usage(format!(
            "This runs inside chat {own}, so its team commands act for that chat only, not for {id}. Leave --chat out."
        ))),
        _ => Ok(()),
    }
}

fn extract_tool_result(val: Value) -> Result<String, ExecError> {
    let is_error = val.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let text = val
        .get("content")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if is_error {
        return Err(ExecError::Usage(text));
    }
    Ok(text)
}

/// Whether this process runs inside the chat it is calling for: the daemon
/// sets the team depth and the chat id in a chat's own processes only. A
/// person or a script at a terminal names the chat itself.
fn inside_chat(ctx: &ExecContext, chat_id: &str) -> bool {
    ctx.env.get_first(&[ENV_TEAM_DEPTH]).is_some()
        && ctx
            .env
            .get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID])
            .is_some_and(|own| own.trim().eq_ignore_ascii_case(chat_id))
}

/// What a spawn that was to wait says when starting the worker left no time.
const NO_TIME_TO_WAIT: &str = "Not waited for: starting the worker took the time this call has. Run `team wait` to wait for its report; otherwise the report reaches the chat as a message.";

async fn run_agent_call(
    ctx: &ExecContext,
    chat_id: &str,
    tool: &str,
    arguments: Value,
) -> Result<(Value, String), ExecError> {
    let outside_turn = !inside_chat(ctx, chat_id);
    let raw = ctx
        .client
        .call_agent_tool_from(chat_id, tool, arguments, outside_turn)
        .await?;
    let text = extract_tool_result(raw.clone())?;
    let parsed_or_raw = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| {
        json!({
            "ok": true,
            "output": text,
            "raw": raw,
        })
    });
    Ok((parsed_or_raw, text))
}

fn text_field<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer).and_then(Value::as_str)
}

/// One model of an App's catalog as the team listing words it: the model,
/// whether a fresh chat runs it, and the efforts it takes.
fn model_words(model: &Value) -> String {
    let name = text_field(model, "/model").unwrap_or("-");
    let default = if model.get("is_default").and_then(Value::as_bool) == Some(true) {
        " (default)"
    } else {
        ""
    };
    let efforts: Vec<&str> = model
        .get("reasoning_efforts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if efforts.is_empty() {
        format!("{name}{default}")
    } else {
        format!("{name}{default} [effort: {}]", efforts.join(", "))
    }
}

/// The Apps a worker can run on, read without a chat. The daemon's team
/// tool answers only for a running chat, but the App list, the team
/// settings and an App's model catalog belong to no chat. An App counts
/// when it is installed, turned on, not signed out, and allowed by the
/// team settings (which allow every App when they name none).
async fn worker_apps_without_a_chat(
    ctx: &ExecContext,
    wanted: Option<&str>,
) -> Result<CommandOutput, ExecError> {
    ctx.client.require_local("team orchestration")?;
    let settings = ctx.client.team_settings_get().await?;
    if settings.get("tools").and_then(Value::as_bool) == Some(false) {
        return Err(ExecError::Usage(
            "Team tools are turned off in Settings > Worker chats.".into(),
        ));
    }
    let allowed: Vec<&str> = settings
        .get("harnesses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let capabilities = ctx.client.capabilities().await?;
    let usable: Vec<&Value> = capabilities
        .get("harnesses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|app| {
            app.get("available").and_then(Value::as_bool) == Some(true)
                && app.get("enabled").and_then(Value::as_bool) == Some(true)
                && app.get("signed_in").and_then(Value::as_bool) != Some(false)
        })
        .filter(|app| {
            let id = text_field(app, "/id").unwrap_or_default();
            allowed.is_empty() || allowed.contains(&id)
        })
        .collect();
    if usable.is_empty() {
        return Err(ExecError::Usage(
            "No App is available for workers: none is installed and signed in, or the team settings allow none (Settings > Worker chats)."
                .into(),
        ));
    }
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    let chosen: Vec<&Value> = match wanted {
        None => usable,
        Some(want) => {
            let found = usable
                .iter()
                .find(|app| text_field(app, "/id").is_some_and(|id| id.eq_ignore_ascii_case(want)));
            match found {
                Some(app) => vec![*app],
                None => {
                    let names: Vec<&str> = usable
                        .iter()
                        .filter_map(|app| text_field(app, "/id"))
                        .collect();
                    return Err(ExecError::Usage(format!(
                        "\"{want}\" is not an App a worker can run on. You can use: {}.",
                        names.join(", ")
                    )));
                }
            }
        }
    };

    let mut listed = Vec::new();
    let mut lines = vec!["Apps a worker can run on:".to_string()];
    for app in chosen {
        let id = text_field(app, "/id").unwrap_or("-");
        let name = text_field(app, "/name").unwrap_or(id);
        let mut entry = json!({ "id": id, "name": name });
        lines.push(format!("- {id} ({name})"));

        // The model catalog only when one App was asked for, as the team
        // tool does: it is one request per App.
        if wanted.is_some() {
            match ctx.client.harness_models(id).await {
                Ok(models) => {
                    let words: Vec<String> = models
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(model_words)
                        .collect();
                    lines.push(if words.is_empty() {
                        "  models: it picks its own default".to_string()
                    } else {
                        format!("  models: {}", words.join("; "))
                    });
                    entry["models"] = models;
                }
                Err(err) => lines.push(format!("  models: could not be read ({err})")),
            }
        }

        // The word the team settings set for this App's workers, when the
        // App knows it; else the App's own default.
        let knows = |word: &str| {
            app.get("permission_modes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|mode| text_field(mode, "/w") == Some(word))
        };
        let set = settings
            .pointer(&format!("/permissions/{id}"))
            .and_then(Value::as_str)
            .filter(|word| knows(word));
        let default = text_field(app, "/default_permission");
        match (set, default) {
            (Some(word), _) => {
                entry["permission"] = json!(word);
                entry["permission_source"] = json!("settings");
                lines.push(format!(
                    "  permission: workers run with \"{word}\", as set in Settings > Worker chats"
                ));
            }
            (None, Some(word)) => {
                entry["permission"] = json!(word);
                entry["permission_source"] = json!("default");
                lines.push(format!(
                    "  permission: workers run with their lead chat's, else with its default (\"{word}\")"
                ));
            }
            (None, None) => lines.push(
                "  permission: workers run with their lead chat's, else with its default"
                    .to_string(),
            ),
        }
        listed.push(entry);
    }
    Ok(CommandOutput::new(json!({ "harnesses": listed })).with_human(lines.join("\n")))
}

/// One chat of a team as fields.
fn member_fields(chat: &Value) -> Value {
    let field = |pointer: &str| chat.pointer(pointer).cloned().unwrap_or(Value::Null);
    json!({
        "id": field("/id"),
        "title": field("/title"),
        "harness": field("/harness"),
        "model": field("/model"),
        "effort": field("/effort"),
        "status": field("/status"),
        "last_error": field("/last_error"),
        "depth": chat.pointer("/parent/depth").cloned().unwrap_or(json!(0)),
        "parent": field("/parent/chat"),
        "role": field("/parent/role"),
        "brief": field("/parent/brief"),
        "start_id": field("/parent/start_id"),
        "workspace": field("/workspace"),
        "workspace_mode": field("/parent/workspace_mode"),
        "worktree_branch": field("/parent/worktree_branch"),
    })
}

/// A chat's team as fields, read from the chat list: every worker names the
/// chat that started it, so the workers of `chat_id` are the chats whose
/// parents lead back to it. A lead comes before its own workers.
fn team_fields(chat_id: &str, chats: &Value) -> Value {
    let rows: Vec<&Value> = chats.as_array().into_iter().flatten().collect();
    let by_id = |id: &str| {
        rows.iter()
            .find(|row| text_field(row, "/id").is_some_and(|own| own.eq_ignore_ascii_case(id)))
            .copied()
    };
    let me = by_id(chat_id);
    let lead = me
        .and_then(|chat| text_field(chat, "/parent/chat"))
        .and_then(by_id);

    let mut workers = Vec::new();
    let mut seen = HashSet::from([chat_id.to_ascii_lowercase()]);
    let mut leads = vec![chat_id.to_ascii_lowercase()];
    while !leads.is_empty() {
        let mut next = Vec::new();
        for lead_id in &leads {
            for row in &rows {
                let started_here = text_field(row, "/parent/chat")
                    .is_some_and(|parent| parent.eq_ignore_ascii_case(lead_id));
                let Some(id) = text_field(row, "/id").filter(|_| started_here) else {
                    continue;
                };
                if seen.insert(id.to_ascii_lowercase()) {
                    workers.push(member_fields(row));
                    next.push(id.to_ascii_lowercase());
                }
            }
        }
        leads = next;
    }
    json!({
        "chat": me.map(member_fields),
        "lead": lead.map(member_fields),
        "workers": workers,
    })
}

pub async fn run_team(cmd: TeamCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        TeamCommand::Skill => Ok(CommandOutput::new(json!({ "skill": TEAM_SKILL_MD }))
            .with_human(TEAM_SKILL_MD.to_string())),
        TeamCommand::SettingsGet => Ok(CommandOutput::new(ctx.client.team_settings_get().await?)),
        TeamCommand::SettingsSet { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.team_settings_set(body).await?,
            ))
        }
        TeamCommand::Harnesses { harness, chat } => {
            let Some(selector) = chat_selector(chat, ctx) else {
                return worker_apps_without_a_chat(ctx, harness.as_deref()).await;
            };
            let id = resolve_chat_id(&ctx.client, &selector).await?;
            refuse_another_chat(ctx, &id)?;
            let mut args = json!({ "action": "harnesses" });
            if let Some(h) = harness {
                args["harness"] = Value::String(h);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_query", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Spawn {
            harness,
            brief,
            title,
            model,
            effort,
            workspace,
            branch,
            base_branch,
            start_id,
            machine,
            wait,
            chat,
        } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let brief_text = read_arg_or_stdin(&brief).map_err(ExecError::Usage)?;
            let mut args = json!({
                "action": "spawn",
                "harness": harness,
                "brief": brief_text,
            });
            if let Some(v) = title {
                args["title"] = Value::String(v);
            }
            if let Some(v) = model {
                args["model"] = Value::String(v);
            }
            if let Some(v) = effort {
                args["effort"] = Value::String(v);
            }
            if let Some(v) = workspace {
                args["workspace"] = Value::String(v);
            }
            if let Some(v) = branch {
                args["branch"] = Value::String(v);
            }
            if let Some(v) = base_branch {
                args["base_branch"] = Value::String(v);
            }
            if let Some(v) = start_id {
                args["start_id"] = Value::String(v);
            }
            if let Some(v) = machine {
                args["machine"] = Value::String(v);
            }
            let (mut val, mut human) = run_agent_call(ctx, &id, "agents_act", args).await?;
            if let Some(timeout_s) = wait {
                let worker_id = val
                    .get("agent")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| ExecError::Usage("spawn returned no agent id".into()))?;
                let wait_text = if ctx.client.has_time_for_a_team_wait() {
                    run_agent_call(
                        ctx,
                        &id,
                        "agents_query",
                        json!({
                            "action": "wait",
                            "agent": worker_id,
                            "timeout_s": timeout_s,
                        }),
                    )
                    .await?
                    .1
                } else {
                    NO_TIME_TO_WAIT.to_string()
                };
                val["wait_output"] = Value::String(wait_text.clone());
                human = format!("{human}\n\n{wait_text}");
            }
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::List { chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (mut val, human) =
                run_agent_call(ctx, &id, "agents_query", json!({ "action": "list" })).await?;
            // The team tool answers in words. For a script, the same team is
            // added as fields from the chat list.
            if matches!(ctx.output_format, OutputFormat::Json | OutputFormat::Jsonl) {
                let chats = ctx.client.list_chats().await?;
                if let (Some(out), Value::Object(team)) =
                    (val.as_object_mut(), team_fields(&id, &chats))
                {
                    out.extend(team);
                }
            }
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Read {
            agent,
            tail,
            before,
            chat,
        } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let mut args = json!({ "action": "read", "agent": agent });
            if let Some(t) = tail {
                args["tail"] = json!(t);
            }
            if let Some(before) = before {
                args["before"] = json!(before);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_query", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Diff {
            agent,
            stat,
            path,
            page,
            chat,
        } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let mut args = json!({ "action": "diff", "agent": agent, "stat": stat });
            if let Some(path) = path {
                args["path"] = json!(path);
            }
            if let Some(page) = page {
                args["page"] = json!(page);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_query", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Wait {
            agent,
            mode,
            timeout,
            chat,
        } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let mut args = json!({
                "action": "wait",
                "wait_mode": mode,
                "timeout_s": timeout,
            });
            if let Some(a) = agent {
                args["agent"] = Value::String(a);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_query", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Message {
            agent,
            text,
            steer,
            release,
            chat,
        } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let msg = read_arg_or_stdin(&text).map_err(ExecError::Usage)?;
            let (val, human) = run_agent_call(
                ctx,
                &id,
                "agents_act",
                json!({
                    "action": "message",
                    "agent": agent,
                    "text": msg,
                    "mode": if steer {
                        "steer"
                    } else if release {
                        "release"
                    } else {
                        "queue"
                    },
                }),
            )
            .await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Report { text, status, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let msg = read_arg_or_stdin(&text).map_err(ExecError::Usage)?;
            let mut args = json!({ "action": "report", "text": msg });
            if let Some(s) = status {
                args["status"] = Value::String(s);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_act", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Interrupt { agent, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) = run_agent_call(
                ctx,
                &id,
                "agents_act",
                json!({ "action": "interrupt", "agent": agent }),
            )
            .await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Resume { agent, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) = run_agent_call(
                ctx,
                &id,
                "agents_act",
                json!({ "action": "resume", "agent": agent }),
            )
            .await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Stop {
            chat_id,
            agent,
            chat,
        } => {
            if let Some(worker) = agent {
                let id = resolve_team_chat(chat.or(chat_id), ctx).await?;
                let (val, human) = run_agent_call(
                    ctx,
                    &id,
                    "agents_act",
                    json!({ "action": "stop", "agent": worker }),
                )
                .await?;
                Ok(CommandOutput::new(val).with_human(human))
            } else {
                let id = resolve_team_chat(chat.or(chat_id), ctx).await?;
                let val = ctx.client.stop_chat_team(&id).await?;
                Ok(CommandOutput::new(val).with_human(format!("stopped team for {id}")))
            }
        }
        TeamCommand::StopAll { chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) =
                run_agent_call(ctx, &id, "agents_act", json!({ "action": "stop_all" })).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Clean { agent, force, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let mut args = json!({ "action": "clean", "agent": agent });
            if force {
                args["force"] = Value::Bool(true);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_act", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Machines { chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) =
                run_agent_call(ctx, &id, "agents_query", json!({ "action": "machines" })).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::DaemonClient;
    use crate::config::{CliConfig, EnvLookup};

    /// A context whose daemon is never there: a command that gets as far as
    /// asking it fails with a connection error, not a refusal.
    fn inside(env: &[(&str, &str)]) -> ExecContext {
        let dir = tempfile::tempdir().unwrap();
        let config = CliConfig::resolve(
            Some("http://127.0.0.1:9"),
            Some("token"),
            Some(dir.path()),
            &EnvLookup::from_pairs([]),
            true,
        )
        .unwrap();
        ExecContext {
            client: DaemonClient::new(config),
            env: EnvLookup::from_pairs(env.iter().copied()),
            is_tty: false,
            request_id: None,
            output_format: OutputFormat::Json,
        }
    }

    fn spawn_as(chat: Option<&str>) -> TeamCommand {
        TeamCommand::Spawn {
            harness: "codex".into(),
            brief: "go".into(),
            title: None,
            model: None,
            effort: None,
            workspace: None,
            branch: None,
            base_branch: None,
            start_id: None,
            machine: None,
            wait: None,
            chat: chat.map(String::from),
        }
    }

    #[tokio::test]
    async fn an_agent_acts_for_its_own_chat_only() {
        let own = "11111111-1111-4111-8111-111111111111";
        let lead = "22222222-2222-4222-8222-222222222222";
        let ctx = inside(&[(ENV_RMA_CHAT_ID, own), (ENV_TEAM_DEPTH, "2")]);
        // Naming its lead is refused before anything is asked of the daemon.
        match run_team(spawn_as(Some(lead)), &ctx).await {
            Err(ExecError::Usage(why)) => assert!(why.contains(lead), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
        let stop = TeamCommand::Stop {
            chat_id: Some(lead.into()),
            agent: None,
            chat: None,
        };
        assert!(matches!(
            run_team(stop, &ctx).await,
            Err(ExecError::Usage(_))
        ));
        // Its own chat, named or not, goes on to the daemon.
        for chat in [None, Some(own)] {
            assert!(
                !matches!(
                    run_team(spawn_as(chat), &ctx).await,
                    Err(ExecError::Usage(_))
                ),
                "{chat:?}"
            );
        }
        // A person at a terminal may name any chat.
        let terminal = inside(&[(ENV_RMA_CHAT_ID, own)]);
        assert!(!matches!(
            run_team(spawn_as(Some(lead)), &terminal).await,
            Err(ExecError::Usage(_))
        ));
    }
}
