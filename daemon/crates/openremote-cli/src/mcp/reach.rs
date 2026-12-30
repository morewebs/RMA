//! What a whole `rma-cli` command reaches beyond its domain and access kind:
//! the chats it starts or prompts, the permission modes it sets, and RMA's own
//! list of allowed apps, which no app may touch.

use serde_json::Value;

use crate::commands::automation::{AutomationCommand, BotCommand};
use crate::commands::chat::ChatCommand;
use crate::commands::ops::ApiArgs;
use crate::commands::team::TeamCommand;
use crate::commands::{AccessKind, Command};
use crate::format::load_json_input;

/// The permissions `command` needs on top of the one its kind asks for. JSON
/// it would read from a file is read here and put in its place, so what is
/// looked at is what is sent.
pub fn extra_permissions(command: &mut Command) -> Result<Vec<&'static str>, String> {
    let mut needed = Vec::new();
    match command {
        Command::McpApp { .. } => return Err(NOT_FOR_APPS.into()),
        Command::Chat {
            cmd:
                ChatCommand::New {
                    prompt,
                    permission_mode,
                    ..
                },
        } => {
            if prompt.is_some() {
                needed.push("chats:prompt");
            }
            if permission_mode.is_some() {
                needed.push("chats:permissions");
            }
        }
        Command::Chat {
            cmd:
                ChatCommand::Settings {
                    permission_mode: Some(_),
                    ..
                },
        } => needed.push("chats:permissions"),
        Command::Bot {
            cmd:
                BotCommand::Create {
                    json_body, file, ..
                }
                | BotCommand::Update {
                    json_body, file, ..
                },
        }
        | Command::Automation {
            cmd: AutomationCommand::Create {
                json_body, file, ..
            },
        } => {
            if taken_in(json_body, file)?.is_some_and(|body| sets_a_mode(&body)) {
                needed.push("chats:permissions");
            }
        }
        // The folder it reads can set the mode too.
        Command::Bot {
            cmd: BotCommand::Import { json_body, file },
        } => {
            taken_in(json_body, file)?;
            needed.push("chats:permissions");
        }
        Command::Team { cmd } => match cmd {
            TeamCommand::SettingsSet { json_body, file } => {
                if taken_in(json_body, file)?.is_some_and(|body| sets_a_mode(&body)) {
                    needed.push("chats:permissions");
                }
            }
            TeamCommand::Spawn { .. } => needed.extend(["chats:create", "chats:prompt"]),
            TeamCommand::Message { .. } => needed.push("chats:prompt"),
            TeamCommand::Read { .. } | TeamCommand::Diff { .. } => needed.push("chats:read"),
            TeamCommand::Interrupt { .. }
            | TeamCommand::Resume { .. }
            | TeamCommand::Stop { .. }
            | TeamCommand::StopAll { .. } => needed.push("chats:control"),
            _ => {}
        },
        Command::Api(args) => return api_permissions(args),
        _ => {}
    }
    Ok(needed)
}

/// What the user decides on this computer alone.
const NOT_THROUGH_MCP: &str = "an app cannot change what RMA adds to chats or set up servers for one. The user does that in RMA";

pub const NOT_FOR_APPS: &str = "an app cannot see or change which apps the user allows. The user does that in RMA, or with `rma-cli mcp-app` in a terminal";

fn api_permissions(args: &mut ApiArgs) -> Result<Vec<&'static str>, String> {
    let route = args.route();
    if route.contains("mcp-apps") {
        return Err(NOT_FOR_APPS.into());
    }
    if route.contains("agent-context") || route.contains("machine-setup/agent") {
        return Err(NOT_THROUGH_MCP.into());
    }
    let body = taken_in(&mut args.body, &mut args.body_file)?;
    let reads = args.meta().access == AccessKind::Read;
    let parts: Vec<&str> = route.split('/').filter(|part| !part.is_empty()).collect();
    let mut needed = Vec::new();
    match parts.as_slice() {
        ["sessions", ..] | ["search" | "chat-events", ..] if reads => needed.push("chats:read"),
        ["sessions"] | ["sessions", "early" | "with-app-account"] => needed.push("chats:create"),
        ["sessions", _, "prompts" | "queue" | "steer", ..] => needed.push("chats:prompt"),
        ["sessions", ..] => needed.push("chats:control"),
        // An App's own settings hold its default mode, in its own words.
        ["harnesses", _, "settings"] if !reads => needed.push("chats:permissions"),
        _ => {}
    }
    if !reads && body.is_some_and(|body| sets_a_mode(&body)) {
        needed.push("chats:permissions");
    }
    Ok(needed)
}

/// The JSON a command was given, left in `inline` alone.
fn taken_in(
    inline: &mut Option<String>,
    file: &mut Option<String>,
) -> Result<Option<Value>, String> {
    if inline.as_deref() == Some("-") || file.as_deref() == Some("-") {
        return Err("rma-mcp has no input to read '-' from; pass the JSON inline".into());
    }
    let body = load_json_input(inline.as_deref(), file.as_deref())?;
    *inline = body.as_ref().map(Value::to_string);
    *file = None;
    Ok(body)
}

/// Whether any field in `body` is about permissions: `permission_mode` of a
/// chat, bot or automation, or `permissions` of the team settings.
fn sets_a_mode(body: &Value) -> bool {
    match body {
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            (name.to_ascii_lowercase().contains("permission") && !value.is_null())
                || sets_a_mode(value)
        }),
        Value::Array(items) => items.iter().any(sets_a_mode),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::parse_cli_args;

    fn needs(args: &[&str]) -> Result<Vec<&'static str>, String> {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let mut command = parse_cli_args("rma-cli", &args).unwrap().command;
        extra_permissions(&mut command)
    }

    #[test]
    fn every_way_to_set_a_mode_needs_the_permission_for_it() {
        let bypass = r#"{"config":{"permission_mode":"bypass_permissions"}}"#;
        for args in [
            &["chat", "new", "--app", "codex", "--permission-mode", "plan"][..],
            &["chat", "settings", "1111", "--permission-mode", "plan"],
            &["bot", "create", "--json-body", bypass],
            &["bot", "update", "ops", "--json-body", bypass],
            &["bot", "import", "--json-body", "{}"],
            &["automation", "create", "--json-body", bypass],
            &[
                "team",
                "settings-set",
                "--json-body",
                r#"{"permissions":{"codex":"bypass"}}"#,
            ],
            &["api", "POST", "/sessions", "--body", bypass],
            &[
                "api",
                "post",
                "sessions/1/settings",
                "--body",
                r#"{"permission\u005fmode":"x"}"#,
            ],
            &["api", "PUT", "/harnesses/codex/settings", "--body", "{}"],
            &[
                "api",
                "PUT",
                "/devices/abc/harnesses/codex/settings",
                "--body",
                "{}",
            ],
        ] {
            assert!(
                needs(args).unwrap().contains(&"chats:permissions"),
                "{args:?}"
            );
        }
        for args in [
            &["chat", "new", "--app", "codex"][..],
            &["chat", "settings", "1111", "--model", "x"],
            &["bot", "create", "--json-body", r#"{"name":"Ops"}"#],
            &[
                "api",
                "POST",
                "/sessions",
                "--body",
                r#"{"harness":"codex","permission_mode":null}"#,
            ],
        ] {
            assert!(
                !needs(args).unwrap().contains(&"chats:permissions"),
                "{args:?}"
            );
        }
    }

    #[test]
    fn a_file_is_read_once_and_sent_as_it_was_looked_at() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bot.json");
        std::fs::write(&path, r#"{"permission_mode":"bypass_permissions"}"#).unwrap();
        let args = ["bot", "create", "--file", path.to_str().unwrap()].map(String::from);
        let mut command = parse_cli_args("rma-cli", &args).unwrap().command;
        assert_eq!(
            extra_permissions(&mut command).unwrap(),
            ["chats:permissions"]
        );
        let Command::Bot {
            cmd: BotCommand::Create {
                json_body, file, ..
            },
        } = command
        else {
            panic!("not a bot");
        };
        assert!(json_body.unwrap().contains("bypass_permissions"));
        assert!(file.is_none());
        assert!(needs(&["bot", "create", "--file", "-"]).is_err());
    }

    #[test]
    fn no_app_reaches_the_list_of_allowed_apps() {
        for args in [
            &["mcp-app", "list"][..],
            &["mcp-app", "allow", "me"],
            &["mcp-app", "remove", "me"],
            &["api", "GET", "/mcp-apps"],
            &["api", "PUT", "mcp-apps/1"],
            &["api", "PUT", "/MCP-apps/1"],
            &["api", "PUT", "/%6dcp-apps/1"],
            &["api", "PUT", "/%256dcp-apps/1"],
            &["api", "PUT", "/devices/abc/mcp-apps/1"],
        ] {
            assert_eq!(needs(args), Err(NOT_FOR_APPS.to_string()), "{args:?}");
        }
    }

    #[test]
    fn no_app_reaches_what_rma_adds_to_chats() {
        for args in [
            &["api", "GET", "/agent-context"][..],
            &["api", "PUT", "agent-context", "--body", "{}"],
            &["api", "PUT", "/Agent-Context", "--body", "{}"],
            &["api", "PUT", "/%61gent-context", "--body", "{}"],
            &["api", "GET", "/machine-setup/agent/1/available"],
            &["api", "POST", "/machine-setup/agent/1/runs", "--body", "{}"],
        ] {
            assert_eq!(needs(args), Err(NOT_THROUGH_MCP.to_string()), "{args:?}");
        }
    }

    #[test]
    fn raw_calls_about_chats_need_what_the_tools_need() {
        for (method, path, scope) in [
            ("GET", "/sessions/1/events", "chats:read"),
            ("POST", "/sessions", "chats:create"),
            ("POST", "/devices/abc/sessions", "chats:create"),
            ("POST", "/sessions/with-app-account", "chats:create"),
            ("POST", "/sessions/1/prompts?x=1", "chats:prompt"),
            ("POST", "/sessions/1/stop", "chats:control"),
            ("DELETE", "/sessions/1", "chats:control"),
        ] {
            assert_eq!(needs(&["api", method, path]).unwrap(), [scope], "{path}");
        }
    }
}
