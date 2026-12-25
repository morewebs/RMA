//! RMA Bots (full CRUD, soul/memory/history/undo, ACL, connectors, guard,
//! templates, import, activity) and Automations (CRUD, enable/pause/resume,
//! run, webhook trigger).

use clap::Subcommand;
use serde_json::{Value, json};

use crate::format::{CommandOutput, load_json_input, load_text_input, render_table};
use crate::resolve::{resolve_automation_id, resolve_bot_id};

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

/// The JSON body with the account given beside it.
fn on_account(mut body: Value, account: Option<String>) -> Value {
    if let (Some(account), Some(fields)) = (account, body.as_object_mut()) {
        fields.insert("app_account_id".into(), Value::String(account));
    }
    body
}

// ---- Bots ----

#[derive(Subcommand, Debug, Clone)]
pub enum BotCommand {
    /// List configured local bots.
    List {
        /// Include full bot configs (`?include=full`).
        #[arg(long)]
        full: bool,
    },
    /// List starter bot templates.
    Templates,
    /// Inspect one bot by ID, `@handle`, or name.
    Get { bot: String },
    /// Create a bot from JSON specification (`--json-body` or `--file`).
    Create {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
        /// Run on this added App account ID. An empty value goes back to the
        /// App's existing sign-in.
        #[arg(long)]
        app_account_id: Option<String>,
    },
    /// Patch a bot's configuration from JSON.
    Update {
        bot: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
        /// Run on this added App account ID. An empty value goes back to the
        /// App's existing sign-in.
        #[arg(long)]
        app_account_id: Option<String>,
    },
    /// Delete a bot.
    Delete { bot: String },
    /// Import a bot folder from JSON options (`--json-body` or `--file`).
    Import {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Read a bot's `SOUL.md` prompt document.
    SoulGet { bot: String },
    /// Replace a bot's `SOUL.md` from inline content, `--file`, or stdin (`-`).
    SoulSet {
        bot: String,
        content: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Read a bot's `MEMORY.md` document.
    MemoryGet { bot: String },
    /// Replace a bot's `MEMORY.md` from inline content, `--file`, or stdin (`-`).
    MemorySet {
        bot: String,
        content: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// List saved `MEMORY.md` snapshots.
    MemoryHistory { bot: String },
    /// Restore a bot's memory to its previous snapshot (or a specific `--snapshot`).
    MemoryUndo {
        bot: String,
        #[arg(long)]
        snapshot: Option<String>,
    },
    /// Read a bot's ACL rules.
    AclGet { bot: String },
    /// Replace a bot's ACL rules from JSON.
    AclSet {
        bot: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Evaluate an ACL check request against a bot.
    AclCheck {
        bot: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Read a bot's connector settings.
    ConnectorsGet { bot: String },
    /// Replace a bot's connector settings from JSON.
    ConnectorsSet {
        bot: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Dry-run a Safety Guard check against a bot.
    GuardCheck {
        bot: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Show recent audit/activity entries for a bot.
    Activity {
        bot: String,
        #[arg(long)]
        limit: Option<usize>,
    },
}

impl BotCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List { .. }
            | Self::Templates
            | Self::Get { .. }
            | Self::SoulGet { .. }
            | Self::MemoryGet { .. }
            | Self::MemoryHistory { .. }
            | Self::AclGet { .. }
            | Self::AclCheck { .. }
            | Self::ConnectorsGet { .. }
            | Self::GuardCheck { .. }
            | Self::Activity { .. } => AccessKind::Read,
            Self::Delete { .. } => AccessKind::Control,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::Bots, access)
    }
}

pub async fn run_bot(cmd: BotCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        BotCommand::List { full } => {
            let val = ctx.client.list_bots(full).await?;
            let items = val
                .as_array()
                .or_else(|| val.get("bots").and_then(Value::as_array));
            let rows: Vec<Vec<String>> = items
                .into_iter()
                .flatten()
                .map(|row| {
                    vec![
                        row.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        row.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        row.get("harness_id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        row.get("handle")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "NAME", "APP", "HANDLE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        BotCommand::Templates => {
            let val = ctx.client.list_bot_templates().await?;
            let items = val
                .as_array()
                .or_else(|| val.get("templates").and_then(Value::as_array));
            let rows: Vec<Vec<String>> = items
                .into_iter()
                .flatten()
                .map(|row| {
                    vec![
                        row.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        row.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "NAME"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        BotCommand::Get { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            Ok(CommandOutput::new(ctx.client.get_bot(&id).await?))
        }
        BotCommand::Create {
            json_body,
            file,
            app_account_id,
        } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            let body = on_account(body, app_account_id);
            Ok(CommandOutput::new(ctx.client.create_bot(body).await?))
        }
        BotCommand::Update {
            bot,
            json_body,
            file,
            app_account_id,
        } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            let body = on_account(body, app_account_id);
            Ok(CommandOutput::new(ctx.client.update_bot(&id, body).await?))
        }
        BotCommand::Delete { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let val = ctx.client.delete_bot(&id).await?;
            Ok(
                CommandOutput::new(json!({ "deleted": id, "response": val }))
                    .with_human(format!("deleted bot {id}")),
            )
        }
        BotCommand::Import { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(ctx.client.import_bot(body).await?))
        }
        BotCommand::SoulGet { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let val = ctx.client.get_bot_soul(&id).await?;
            let text = val
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(CommandOutput::new(val).with_human(text))
        }
        BotCommand::SoulSet { bot, content, file } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let text =
                load_text_input(content.as_deref(), file.as_deref()).map_err(ExecError::Usage)?;
            let val = ctx.client.set_bot_soul(&id, &text).await?;
            Ok(CommandOutput::new(val).with_human(format!("updated soul for bot {id}")))
        }
        BotCommand::MemoryGet { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let val = ctx.client.get_bot_memory(&id).await?;
            let text = val
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(CommandOutput::new(val).with_human(text))
        }
        BotCommand::MemorySet { bot, content, file } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let text =
                load_text_input(content.as_deref(), file.as_deref()).map_err(ExecError::Usage)?;
            let val = ctx.client.set_bot_memory(&id, &text).await?;
            Ok(CommandOutput::new(val).with_human(format!("updated memory for bot {id}")))
        }
        BotCommand::MemoryHistory { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            Ok(CommandOutput::new(
                ctx.client.bot_memory_history(&id).await?,
            ))
        }
        BotCommand::MemoryUndo { bot, snapshot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let val = ctx.client.bot_memory_undo(&id, snapshot.as_deref()).await?;
            Ok(CommandOutput::new(val).with_human(format!("restored memory for bot {id}")))
        }
        BotCommand::AclGet { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            Ok(CommandOutput::new(ctx.client.get_bot_acl(&id).await?))
        }
        BotCommand::AclSet {
            bot,
            json_body,
            file,
        } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(ctx.client.set_bot_acl(&id, body).await?))
        }
        BotCommand::AclCheck {
            bot,
            json_body,
            file,
        } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.check_bot_acl(&id, body).await?,
            ))
        }
        BotCommand::ConnectorsGet { bot } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            Ok(CommandOutput::new(
                ctx.client.get_bot_connectors(&id).await?,
            ))
        }
        BotCommand::ConnectorsSet {
            bot,
            json_body,
            file,
        } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.set_bot_connectors(&id, body).await?,
            ))
        }
        BotCommand::GuardCheck {
            bot,
            json_body,
            file,
        } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.check_bot_guard(&id, body).await?,
            ))
        }
        BotCommand::Activity { bot, limit } => {
            let id = resolve_bot_id(&ctx.client, &bot).await?;
            Ok(CommandOutput::new(
                ctx.client.bot_activity(&id, limit).await?,
            ))
        }
    }
}

// ---- Automations ----

#[derive(Subcommand, Debug, Clone)]
pub enum AutomationCommand {
    /// List configured automation rules.
    List,
    /// Create or update an automation rule from JSON (`--json-body` or `--file`).
    Create {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
        /// Run on this added App account ID. An empty value goes back to the
        /// App's existing sign-in.
        #[arg(long)]
        app_account_id: Option<String>,
    },
    /// Delete an automation rule.
    Delete { rule: String },
    /// Trigger an automation rule immediately.
    Run { rule: String },
    /// Pause (or with `--resume`, resume) an automation rule.
    Pause {
        rule: String,
        #[arg(long)]
        resume: bool,
    },
    /// Enable an automation rule.
    Enable { rule: String },
    /// Disable an automation rule.
    Disable { rule: String },
    /// Trigger a webhook automation (`/hooks/{id}`).
    Webhook {
        hook_id: String,
        #[arg(long)]
        key: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
}

impl AutomationCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List => AccessKind::Read,
            Self::Delete { .. } => AccessKind::Control,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::Automations, access)
    }
}

pub async fn run_automation(
    cmd: AutomationCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        AutomationCommand::List => {
            let val = ctx.client.list_automations().await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                    vec![
                        row.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        if enabled { "enabled" } else { "paused" }.to_string(),
                        row.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "STATE", "NAME"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        AutomationCommand::Create {
            json_body,
            file,
            app_account_id,
        } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            let body = on_account(body, app_account_id);
            Ok(CommandOutput::new(
                ctx.client
                    .save_automation(body, ctx.request_id.as_deref())
                    .await?,
            ))
        }
        AutomationCommand::Delete { rule } => {
            let id = resolve_automation_id(&ctx.client, &rule).await?;
            let val = ctx
                .client
                .remove_automation(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("deleted automation {id}")))
        }
        AutomationCommand::Run { rule } => {
            let id = resolve_automation_id(&ctx.client, &rule).await?;
            let val = ctx
                .client
                .run_automation_with_id(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("started automation {id}")))
        }
        AutomationCommand::Pause { rule, resume } => {
            let id = resolve_automation_id(&ctx.client, &rule).await?;
            let val = ctx
                .client
                .set_automation_enabled_with_id(&id, resume, ctx.request_id.as_deref())
                .await?;
            let verb = if resume { "resumed" } else { "paused" };
            Ok(CommandOutput::new(val).with_human(format!("{verb} automation {id}")))
        }
        AutomationCommand::Enable { rule } => {
            let id = resolve_automation_id(&ctx.client, &rule).await?;
            let val = ctx
                .client
                .set_automation_enabled_with_id(&id, true, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("enabled automation {id}")))
        }
        AutomationCommand::Disable { rule } => {
            let id = resolve_automation_id(&ctx.client, &rule).await?;
            let val = ctx
                .client
                .set_automation_enabled_with_id(&id, false, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("disabled automation {id}")))
        }
        AutomationCommand::Webhook {
            hook_id,
            key,
            json_body,
            file,
        } => {
            let payload = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .unwrap_or_else(|| json!({}));
            Ok(CommandOutput::new(
                ctx.client.trigger_webhook(&hook_id, &key, payload).await?,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_added_only_when_one_is_named() {
        let body = json!({ "harness_id": "codex" });
        assert_eq!(on_account(body.clone(), None), body);
        let named = on_account(body.clone(), Some("work".into()));
        assert_eq!(named["app_account_id"], "work");
        let back = on_account(named, Some(String::new()));
        assert_eq!(back["app_account_id"], "");
    }
}
