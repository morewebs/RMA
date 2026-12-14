//! Cross-harness agent team orchestration (`rma-cli team` / `rma-cli agents`)
//! backed by the daemon's parent-scoped `/sessions/{id}/agents/call` route
//! and `/agents/settings`.

use clap::Subcommand;
use serde_json::{Value, json};

use crate::config::{ENV_CHAT_ID, ENV_RMA_CHAT_ID};
use crate::format::{CommandOutput, load_json_input, read_arg_or_stdin};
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
    /// List harnesses available to workers (pass a harness id for its model & effort catalog).
    Harnesses {
        harness: Option<String>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Spawn a child worker on any installed harness (supports isolated git worktrees & --wait).
    Spawn {
        /// Target harness id (e.g. claude, codex, opencode, pi, grok, agy).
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
        /// Target machine ("local" or machine name/id).
        #[arg(long)]
        machine: Option<String>,
        /// Wait up to N seconds for the worker to finish after spawning.
        #[arg(long)]
        wait: Option<u64>,
        /// Lead chat id (defaults to RMA_CHAT_ID / OPENREMOTE_CHAT_ID).
        #[arg(long)]
        chat: Option<String>,
    },
    /// List team members (lead, siblings when allowed, and workers).
    List {
        #[arg(long)]
        chat: Option<String>,
    },
    /// Read a worker's condensed transcript.
    Read {
        agent: String,
        #[arg(long)]
        tail: Option<usize>,
        #[arg(long)]
        chat: Option<String>,
    },
    /// Inspect git status and diff for a worker.
    Diff {
        agent: String,
        #[arg(long)]
        stat: bool,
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
        /// Timeout in seconds (1..=40, default 30).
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
    Clean {
        agent: String,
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

fn chat_selector_or_env(explicit: Option<String>, ctx: &ExecContext) -> Result<String, ExecError> {
    explicit
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| ctx.env.get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID]))
        .ok_or_else(|| {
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
    Ok(resolve_chat_id(&ctx.client, &selector).await?)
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

async fn run_agent_call(
    ctx: &ExecContext,
    chat_id: &str,
    tool: &str,
    arguments: Value,
) -> Result<(Value, String), ExecError> {
    let raw = ctx.client.call_agent_tool(chat_id, tool, arguments).await?;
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
            let id = resolve_team_chat(chat, ctx).await?;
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
                let (_, wait_text) = run_agent_call(
                    ctx,
                    &id,
                    "agents_query",
                    json!({
                        "action": "wait",
                        "agent": worker_id,
                        "timeout_s": timeout_s,
                    }),
                )
                .await?;
                val["wait_output"] = Value::String(wait_text.clone());
                human = format!("{human}\n\n{wait_text}");
            }
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::List { chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) =
                run_agent_call(ctx, &id, "agents_query", json!({ "action": "list" })).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Read { agent, tail, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let mut args = json!({ "action": "read", "agent": agent });
            if let Some(t) = tail {
                args["tail"] = json!(t);
            }
            let (val, human) = run_agent_call(ctx, &id, "agents_query", args).await?;
            Ok(CommandOutput::new(val).with_human(human))
        }
        TeamCommand::Diff { agent, stat, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) = run_agent_call(
                ctx,
                &id,
                "agents_query",
                json!({ "action": "diff", "agent": agent, "stat": stat }),
            )
            .await?;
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
                    "mode": if steer { "steer" } else { "queue" },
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
        TeamCommand::Clean { agent, chat } => {
            let id = resolve_team_chat(chat, ctx).await?;
            let (val, human) = run_agent_call(
                ctx,
                &id,
                "agents_act",
                json!({ "action": "clean", "agent": agent }),
            )
            .await?;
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
