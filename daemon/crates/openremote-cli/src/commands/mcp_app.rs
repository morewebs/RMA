//! The apps that use RMA through `rma-mcp`, and what the user lets each do.
//! `allow` is for a person at a terminal: an app that can run commands could
//! otherwise allow itself.

use std::io::{IsTerminal, Write};

use clap::Subcommand;
use serde_json::{Value, json};

use crate::format::{CommandOutput, render_table};

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

#[derive(Subcommand, Debug, Clone)]
pub enum McpAppCommand {
    /// List the apps that use RMA through rma-mcp, and the ones that wait.
    List,
    /// Allow an app to use RMA. Shows what it may do and asks you to type yes.
    Allow {
        /// App name or id, as `mcp-app list` shows it.
        app: String,
        /// Allow only these, comma-separated (default: everything it asked for).
        #[arg(long, value_delimiter = ',')]
        permissions: Option<Vec<String>>,
    },
    /// Take back what an app may do. It has to ask again.
    Remove {
        /// App name or id, as `mcp-app list` shows it.
        app: String,
    },
}

impl McpAppCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List => AccessKind::Read,
            Self::Allow { .. } | Self::Remove { .. } => AccessKind::Control,
        };
        CommandMeta::new(Domain::McpApps, access)
    }
}

fn text<'a>(app: &'a Value, key: &str) -> &'a str {
    app[key].as_str().unwrap_or("-")
}

fn words(app: &Value, key: &str) -> Vec<String> {
    app[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect()
}

fn find<'a>(list: &'a Value, wanted: &str) -> Result<&'a Value, ExecError> {
    let apps = list["apps"].as_array().map_or(&[][..], Vec::as_slice);
    apps.iter()
        .find(|app| text(app, "id") == wanted || text(app, "name").eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            ExecError::Usage(format!(
                "no app called '{wanted}' has asked to use RMA; `rma-cli mcp-app list` shows the ones that have"
            ))
        })
}

pub async fn run_mcp_app(
    cmd: McpAppCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    let list = ctx.client.list_mcp_apps().await?;
    match cmd {
        McpAppCommand::List => {
            let rows: Vec<Vec<String>> = list["apps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|app| {
                    let state = text(app, "state");
                    let shown = if state == "allowed" {
                        "granted"
                    } else {
                        "asked"
                    };
                    vec![
                        text(app, "name").to_string(),
                        state.to_string(),
                        words(app, shown).join(", "),
                    ]
                })
                .collect();
            let human = if rows.is_empty() {
                "No app has asked to use RMA yet.".to_string()
            } else {
                render_table(&["APP", "STATE", "PERMISSIONS"], &rows, ctx.is_tty)
            };
            Ok(CommandOutput::new(list).with_human(human))
        }
        McpAppCommand::Allow { app, permissions } => {
            let app = find(&list, &app)?;
            let granted = permissions.unwrap_or_else(|| words(app, "asked"));
            confirm(app, &granted, &list)?;
            let id = text(app, "id");
            let said = ctx.client.allow_mcp_app(id, &granted).await?;
            let human = format!("{} can now use RMA.", text(&said, "name"));
            Ok(CommandOutput::new(said).with_human(human))
        }
        McpAppCommand::Remove { app } => {
            let app = find(&list, &app)?;
            ctx.client.remove_mcp_app(text(app, "id")).await?;
            let name = text(app, "name");
            Ok(CommandOutput::new(json!({"removed": name}))
                .with_human(format!("{name} can no longer use RMA.")))
        }
    }
}

/// A typed yes from whoever sits at this terminal.
fn confirm(app: &Value, granted: &[String], list: &Value) -> Result<(), ExecError> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(ExecError::PolicyDenied(
            "`mcp-app allow` asks you to type yes, so run it yourself in a terminal, or allow the app in RMA".into(),
        ));
    }
    let labels = list["permissions"].as_array();
    let mut err = std::io::stderr();
    let _ = writeln!(
        err,
        "An app that calls itself \"{}\" will be able to:",
        text(app, "name")
    );
    for id in granted {
        let label = labels
            .into_iter()
            .flatten()
            .find(|one| text(one, "id") == id)
            .map_or(id.as_str(), |one| text(one, "label"));
        let _ = writeln!(err, "  {label} ({id})");
    }
    let _ = write!(err, "Type yes to allow it: ");
    let _ = err.flush();
    let mut answer = String::new();
    let _ = std::io::stdin().read_line(&mut answer);
    if answer.trim().eq_ignore_ascii_case("yes") {
        Ok(())
    } else {
        Err(ExecError::PolicyDenied("nothing was allowed".into()))
    }
}
