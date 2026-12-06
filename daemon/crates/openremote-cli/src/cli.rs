//! Argument parsing, command execution, and output formatting for `openremote`.

use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::client::{ClientError, DaemonClient, SseEvent};
use crate::config::{CliConfig, ENV_CHAT_ID, EnvLookup};

/// Global options accepted before or after any subcommand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalOptions {
    pub json: bool,
    pub url: Option<String>,
    pub token: Option<String>,
    pub data_dir: Option<PathBuf>,
}

/// Top-level parsed CLI invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedArgs {
    pub globals: GlobalOptions,
    pub command: Command,
}

/// Supported CLI subcommands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Health,
    ChatList,
    ChatNew {
        app: String,
        workspace: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        permission_mode: Option<String>,
        fast: bool,
        prompt: Option<String>,
    },
    ChatSend {
        chat_id: Option<String>,
        text: String,
    },
    ChatTail {
        chat_id: Option<String>,
        after: Option<u64>,
        limit: Option<usize>,
    },
    ChatStop {
        chat_id: Option<String>,
    },
    ChatFork {
        chat_id: Option<String>,
        before_message_id: String,
        exclusive: bool,
    },
    ChatRevert {
        chat_id: Option<String>,
        turn_id: String,
        mode: String,
        force: bool,
    },
    MachineList,
    MachineStatus {
        machine_id: Option<String>,
    },
    AutomationList,
    AutomationRun {
        rule_id: String,
    },
    AutomationPause {
        rule_id: String,
        resume: bool,
    },
    Pair {
        remote: bool,
        revoke_all: bool,
        cancel: bool,
        list: bool,
    },
    BotsList,
    BotsTemplates,
}

/// Human-readable CLI help text.
pub fn usage_text() -> &'static str {
    "openremote - local CLI for the OpenRemote daemon\n\
\n\
USAGE:\n\
  openremote [GLOBAL OPTIONS] <command> [args...]\n\
\n\
GLOBAL OPTIONS:\n\
  --json                 Emit machine-readable JSON (NDJSON for chat tail)\n\
  --url <http://...>     Daemon base URL (overrides OPENREMOTE_API_URL)\n\
  --token <token>        Bearer token (overrides OPENREMOTE_TOKEN)\n\
  --data-dir <dir>       Daemon data folder (overrides OPENREMOTE_DATA_DIR)\n\
  -h, --help             Show this help\n\
  -V, --version          Show CLI version\n\
\n\
COMMANDS:\n\
  health\n\
  chat list\n\
  chat new --app <id> [--workspace <dir>] [--model <m>] [--effort <e>] [--permission-mode <p>] [--fast] [--prompt <text>]\n\
  chat send [<chat_id>] <message>            (falls back to OPENREMOTE_CHAT_ID)\n\
  chat tail [<chat_id>] [--after <seq>] [--limit <n>]\n\
  chat stop [<chat_id>]\n\
  chat fork [<chat_id>] --before <message_id> [--inclusive]\n\
  chat revert [<chat_id>] --turn <turn_id> [--mode files_only|files_and_rewind] [--force]\n\
  machine list\n\
  machine status [<machine_id>]\n\
  automation list\n\
  automation run <rule_id>\n\
  automation pause <rule_id> [--resume]\n\
  pair [--remote] [--revoke-all] [--cancel] [--list]\n\
  bots list\n\
  bots templates\n"
}

/// Parse CLI arguments without external argument-parser crates.
pub fn parse_args(raw: &[String]) -> Result<ParsedArgs, String> {
    let mut globals = GlobalOptions::default();
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;

    while i < raw.len() {
        let arg = raw[i].as_str();
        match arg {
            "--json" => globals.json = true,
            "--url" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--url requires a value".to_string())?;
                globals.url = Some(val.clone());
            }
            "--token" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--token requires a value".to_string())?;
                globals.token = Some(val.clone());
            }
            "--data-dir" => {
                i += 1;
                let val = raw
                    .get(i)
                    .ok_or_else(|| "--data-dir requires a value".to_string())?;
                globals.data_dir = Some(PathBuf::from(val));
            }
            "-h" | "--help" => {
                return Ok(ParsedArgs {
                    globals,
                    command: Command::Help,
                });
            }
            "-V" | "--version" if rest.is_empty() => {
                return Ok(ParsedArgs {
                    globals,
                    command: Command::Version,
                });
            }
            _ => rest.push(raw[i].clone()),
        }
        i += 1;
    }

    if rest.is_empty() {
        return Ok(ParsedArgs {
            globals,
            command: Command::Help,
        });
    }

    let command = match rest[0].as_str() {
        "health" => {
            expect_no_args(&rest[1..], "health")?;
            Command::Health
        }
        "chat" => parse_chat(&rest[1..])?,
        "machine" => parse_machine(&rest[1..])?,
        "automation" => parse_automation(&rest[1..])?,
        "pair" => parse_pair(&rest[1..])?,
        "bots" => parse_bots(&rest[1..])?,
        other => return Err(format!("unknown command '{other}'")),
    };

    Ok(ParsedArgs { globals, command })
}

fn expect_no_args(args: &[String], cmd: &str) -> Result<(), String> {
    if let Some(extra) = args.first() {
        return Err(format!("{cmd} takes no arguments (got '{extra}')"));
    }
    Ok(())
}

fn next_flag_value(args: &[String], idx: &mut usize) -> Result<String, String> {
    let flag = args[*idx].as_str();
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn parse_chat(args: &[String]) -> Result<Command, String> {
    let sub = args.first().map(String::as_str).ok_or_else(|| {
        "chat requires a subcommand (list|new|send|tail|stop|fork|revert)".to_string()
    })?;
    let tail = &args[1..];
    match sub {
        "list" => {
            expect_no_args(tail, "chat list")?;
            Ok(Command::ChatList)
        }
        "new" => {
            let mut app: Option<String> = None;
            let mut workspace: Option<String> = None;
            let mut model: Option<String> = None;
            let mut effort: Option<String> = None;
            let mut permission_mode: Option<String> = None;
            let mut fast = false;
            let mut prompt: Option<String> = None;
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--app" | "--harness" => app = Some(next_flag_value(tail, &mut i)?),
                    "--workspace" | "--cwd" => workspace = Some(next_flag_value(tail, &mut i)?),
                    "--model" => model = Some(next_flag_value(tail, &mut i)?),
                    "--effort" => effort = Some(next_flag_value(tail, &mut i)?),
                    "--permission-mode" => permission_mode = Some(next_flag_value(tail, &mut i)?),
                    "--fast" => fast = true,
                    "--prompt" => prompt = Some(next_flag_value(tail, &mut i)?),
                    other => return Err(format!("unknown option '{other}' for chat new")),
                }
                i += 1;
            }
            let app = app
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "chat new requires --app <id>".to_string())?;
            Ok(Command::ChatNew {
                app,
                workspace,
                model,
                effort,
                permission_mode,
                fast,
                prompt,
            })
        }
        "send" => {
            let mut chat_id: Option<String> = None;
            let mut positionals: Vec<String> = Vec::new();
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--chat" | "--id" => chat_id = Some(next_flag_value(tail, &mut i)?),
                    other if other.starts_with('-') && other != "-" => {
                        return Err(format!("unknown option '{other}' for chat send"));
                    }
                    _ => positionals.push(tail[i].clone()),
                }
                i += 1;
            }
            let text = match (chat_id.is_some(), positionals.len()) {
                (true, 1) => positionals.remove(0),
                (false, 1) => positionals.remove(0),
                (false, 2) => {
                    chat_id = Some(positionals.remove(0));
                    positionals.remove(0)
                }
                _ => {
                    return Err(
                        "chat send expects [<chat_id>] <message> (or --chat <id> <message>)"
                            .to_string(),
                    );
                }
            };
            if text.is_empty() {
                return Err("chat send message must not be empty".to_string());
            }
            Ok(Command::ChatSend { chat_id, text })
        }
        "tail" => {
            let mut chat_id: Option<String> = None;
            let mut after: Option<u64> = None;
            let mut limit: Option<usize> = None;
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--chat" | "--id" => chat_id = Some(next_flag_value(tail, &mut i)?),
                    "--after" => {
                        let raw = next_flag_value(tail, &mut i)?;
                        after = Some(raw.parse::<u64>().map_err(|_| {
                            format!("--after expects a sequence number, got '{raw}'")
                        })?);
                    }
                    "--limit" => {
                        let raw = next_flag_value(tail, &mut i)?;
                        let parsed = raw.parse::<usize>().map_err(|_| {
                            format!("--limit expects a positive integer, got '{raw}'")
                        })?;
                        if parsed == 0 {
                            return Err("--limit must be greater than zero".to_string());
                        }
                        limit = Some(parsed);
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option '{other}' for chat tail"));
                    }
                    pos => {
                        if chat_id.is_some() {
                            return Err(format!("unexpected extra argument '{pos}' for chat tail"));
                        }
                        chat_id = Some(pos.to_string());
                    }
                }
                i += 1;
            }
            Ok(Command::ChatTail {
                chat_id,
                after,
                limit,
            })
        }
        "stop" => {
            let mut chat_id: Option<String> = None;
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--chat" | "--id" => chat_id = Some(next_flag_value(tail, &mut i)?),
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option '{other}' for chat stop"));
                    }
                    pos => {
                        if chat_id.is_some() {
                            return Err(format!("unexpected extra argument '{pos}' for chat stop"));
                        }
                        chat_id = Some(pos.to_string());
                    }
                }
                i += 1;
            }
            Ok(Command::ChatStop { chat_id })
        }
        "fork" => {
            let mut chat_id: Option<String> = None;
            let mut before: Option<String> = None;
            let mut exclusive = true;
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--chat" | "--id" => chat_id = Some(next_flag_value(tail, &mut i)?),
                    "--before" | "--before-message" => {
                        before = Some(next_flag_value(tail, &mut i)?)
                    }
                    "--inclusive" => exclusive = false,
                    "--exclusive" => exclusive = true,
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option '{other}' for chat fork"));
                    }
                    pos => {
                        if chat_id.is_some() {
                            return Err(format!("unexpected extra argument '{pos}' for chat fork"));
                        }
                        chat_id = Some(pos.to_string());
                    }
                }
                i += 1;
            }
            let before_message_id = before
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "chat fork requires --before <message_id>".to_string())?;
            Ok(Command::ChatFork {
                chat_id,
                before_message_id,
                exclusive,
            })
        }
        "revert" => {
            let mut chat_id: Option<String> = None;
            let mut turn_id: Option<String> = None;
            let mut mode = "files_only".to_string();
            let mut force = false;
            let mut i = 0;
            while i < tail.len() {
                match tail[i].as_str() {
                    "--chat" | "--id" => chat_id = Some(next_flag_value(tail, &mut i)?),
                    "--turn" => turn_id = Some(next_flag_value(tail, &mut i)?),
                    "--mode" => mode = next_flag_value(tail, &mut i)?,
                    "--force" => force = true,
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option '{other}' for chat revert"));
                    }
                    pos => {
                        if chat_id.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for chat revert"
                            ));
                        }
                        chat_id = Some(pos.to_string());
                    }
                }
                i += 1;
            }
            if !matches!(mode.as_str(), "files_only" | "files_and_rewind") {
                return Err(format!(
                    "chat revert --mode must be 'files_only' or 'files_and_rewind' (got '{mode}')"
                ));
            }
            let turn_id = turn_id
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "chat revert requires --turn <turn_id>".to_string())?;
            Ok(Command::ChatRevert {
                chat_id,
                turn_id,
                mode,
                force,
            })
        }
        other => Err(format!("unknown chat subcommand '{other}'")),
    }
}

fn parse_machine(args: &[String]) -> Result<Command, String> {
    let sub = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| "machine requires a subcommand (list|status)".to_string())?;
    let tail = &args[1..];
    match sub {
        "list" => {
            expect_no_args(tail, "machine list")?;
            Ok(Command::MachineList)
        }
        "status" => match tail {
            [] => Ok(Command::MachineStatus { machine_id: None }),
            [id] if !id.starts_with('-') => Ok(Command::MachineStatus {
                machine_id: Some(id.clone()),
            }),
            [other, ..] => Err(format!("unexpected argument '{other}' for machine status")),
        },
        other => Err(format!("unknown machine subcommand '{other}'")),
    }
}

fn parse_automation(args: &[String]) -> Result<Command, String> {
    let sub = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| "automation requires a subcommand (list|run|pause)".to_string())?;
    let tail = &args[1..];
    match sub {
        "list" => {
            expect_no_args(tail, "automation list")?;
            Ok(Command::AutomationList)
        }
        "run" => match tail {
            [id] if !id.starts_with('-') => Ok(Command::AutomationRun {
                rule_id: id.clone(),
            }),
            [] => Err("automation run requires <rule_id>".to_string()),
            [other, ..] => Err(format!("unexpected argument '{other}' for automation run")),
        },
        "pause" => {
            let mut rule_id: Option<String> = None;
            let mut resume = false;
            for arg in tail {
                match arg.as_str() {
                    "--resume" => resume = true,
                    other if other.starts_with('-') => {
                        return Err(format!("unknown option '{other}' for automation pause"));
                    }
                    pos => {
                        if rule_id.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for automation pause"
                            ));
                        }
                        rule_id = Some(pos.to_string());
                    }
                }
            }
            let rule_id =
                rule_id.ok_or_else(|| "automation pause requires <rule_id>".to_string())?;
            Ok(Command::AutomationPause { rule_id, resume })
        }
        other => Err(format!("unknown automation subcommand '{other}'")),
    }
}

fn parse_pair(args: &[String]) -> Result<Command, String> {
    let mut remote = false;
    let mut revoke_all = false;
    let mut cancel = false;
    let mut list = false;
    for arg in args {
        match arg.as_str() {
            "--remote" => remote = true,
            "--revoke-all" => revoke_all = true,
            "--cancel" => cancel = true,
            "--list" => list = true,
            other => return Err(format!("unknown option '{other}' for pair")),
        }
    }
    let actions = usize::from(revoke_all) + usize::from(cancel) + usize::from(list);
    if actions > 1 || (remote && actions > 0) {
        return Err(
            "pair flags --remote, --revoke-all, --cancel, and --list are mutually exclusive"
                .to_string(),
        );
    }
    Ok(Command::Pair {
        remote,
        revoke_all,
        cancel,
        list,
    })
}

fn parse_bots(args: &[String]) -> Result<Command, String> {
    let sub = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| "bots requires a subcommand (list|templates)".to_string())?;
    let tail = &args[1..];
    match sub {
        "list" => {
            expect_no_args(tail, "bots list")?;
            Ok(Command::BotsList)
        }
        "templates" => {
            expect_no_args(tail, "bots templates")?;
            Ok(Command::BotsTemplates)
        }
        other => Err(format!("unknown bots subcommand '{other}'")),
    }
}

fn resolve_chat_id(explicit: Option<String>, env: &EnvLookup) -> Result<String, String> {
    explicit
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            env.get(ENV_CHAT_ID)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .ok_or_else(|| {
            format!("chat id required: pass <chat_id> or set {ENV_CHAT_ID} in the environment")
        })
}

/// Execute one CLI invocation and return the process exit code.
pub async fn run(
    args: &[String],
    env: &EnvLookup,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> u8 {
    let parsed = match parse_args(args) {
        Ok(parsed) => parsed,
        Err(why) => {
            let _ = writeln!(stderr, "openremote: {why}");
            let _ = writeln!(stderr, "run `openremote --help` for usage");
            return 2;
        }
    };

    match parsed.command {
        Command::Help => {
            let _ = write!(stdout, "{}", usage_text());
            return 0;
        }
        Command::Version => {
            if parsed.globals.json {
                let _ = writeln!(
                    stdout,
                    "{}",
                    json!({ "name": "openremote", "version": env!("CARGO_PKG_VERSION") })
                );
            } else {
                let _ = writeln!(stdout, "openremote {}", env!("CARGO_PKG_VERSION"));
            }
            return 0;
        }
        _ => {}
    }

    let require_token = !matches!(parsed.command, Command::Health);
    let config = match CliConfig::resolve(
        parsed.globals.url.as_deref(),
        parsed.globals.token.as_deref(),
        parsed.globals.data_dir.as_deref(),
        env,
        require_token,
    ) {
        Ok(cfg) => cfg,
        Err(err) => {
            let _ = writeln!(stderr, "openremote: {err}");
            return 1;
        }
    };
    let client = DaemonClient::new(config);
    let json_mode = parsed.globals.json;

    match execute(&client, parsed.command, env, json_mode, stdout).await {
        Ok(()) => 0,
        Err(ExecError::Usage(why)) => {
            let _ = writeln!(stderr, "openremote: {why}");
            2
        }
        Err(ExecError::Client(err)) => {
            if json_mode {
                let payload = match &err {
                    ClientError::HttpStatus {
                        status,
                        message,
                        body,
                        ..
                    } => json!({
                        "ok": false,
                        "status": status,
                        "error": message,
                        "detail": body,
                    }),
                    other => json!({
                        "ok": false,
                        "error": other.to_string(),
                    }),
                };
                let _ = writeln!(stdout, "{payload}");
            } else {
                let _ = writeln!(stderr, "openremote: {err}");
            }
            err.exit_code()
        }
    }
}

enum ExecError {
    Usage(String),
    Client(ClientError),
}

impl From<ClientError> for ExecError {
    fn from(value: ClientError) -> Self {
        Self::Client(value)
    }
}

async fn execute(
    client: &DaemonClient,
    command: Command,
    env: &EnvLookup,
    json_mode: bool,
    stdout: &mut dyn Write,
) -> Result<(), ExecError> {
    match command {
        Command::Help | Command::Version => Ok(()),
        Command::Health => {
            let val = client.health().await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                let _ = writeln!(stdout, "{}", if ok { "ok" } else { "unhealthy" });
            }
            Ok(())
        }
        Command::ChatList => {
            let val = client.list_chats().await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                for row in val.as_array().into_iter().flatten() {
                    let id = row.get("id").and_then(Value::as_str).unwrap_or("-");
                    let status = row.get("status").and_then(Value::as_str).unwrap_or("-");
                    let app = row.get("harness").and_then(Value::as_str).unwrap_or("-");
                    let title = row.get("title").and_then(Value::as_str).unwrap_or("");
                    let _ = writeln!(stdout, "{id}\t{status}\t{app}\t{title}");
                }
            }
            Ok(())
        }
        Command::ChatNew {
            app,
            workspace,
            model,
            effort,
            permission_mode,
            fast,
            prompt,
        } => {
            let mut body = json!({
                "harness": app,
                "fast": fast,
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
            let created = client.create_chat(body).await?;
            let mut final_val = created.clone();
            if let Some(text) = prompt {
                let id = extract_session_id(&created).ok_or_else(|| {
                    ExecError::Client(ClientError::Protocol {
                        method: "POST".to_string(),
                        path: "/sessions".to_string(),
                        reason: "daemon response missing session id".to_string(),
                    })
                })?;
                let sent = client.send_prompt(&id, &text).await?;
                final_val = json!({ "session": created, "prompt": sent });
            }
            if json_mode {
                emit_json(stdout, &final_val);
            } else if let Some(id) = extract_session_id(&created) {
                let _ = writeln!(stdout, "{id}");
            } else {
                emit_json(stdout, &final_val);
            }
            Ok(())
        }
        Command::ChatSend { chat_id, text } => {
            let id = resolve_chat_id(chat_id, env).map_err(ExecError::Usage)?;
            let val = client.send_prompt(&id, &text).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let _ = writeln!(stdout, "sent to {id}");
            }
            Ok(())
        }
        Command::ChatTail {
            chat_id,
            after,
            limit,
        } => {
            let id = resolve_chat_id(chat_id, env).map_err(ExecError::Usage)?;
            client
                .stream_chat_events(&id, after, limit, |ev| {
                    render_sse_event(stdout, ev, json_mode);
                    Ok(())
                })
                .await?;
            Ok(())
        }
        Command::ChatStop { chat_id } => {
            let id = resolve_chat_id(chat_id, env).map_err(ExecError::Usage)?;
            let val = client.stop_chat(&id).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let _ = writeln!(stdout, "stopped {id}");
            }
            Ok(())
        }
        Command::ChatFork {
            chat_id,
            before_message_id,
            exclusive,
        } => {
            let id = resolve_chat_id(chat_id, env).map_err(ExecError::Usage)?;
            let val = client.fork_chat(&id, &before_message_id, exclusive).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else if let Some(new_id) = extract_session_id(&val) {
                let _ = writeln!(stdout, "{new_id}");
            } else {
                emit_json(stdout, &val);
            }
            Ok(())
        }
        Command::ChatRevert {
            chat_id,
            turn_id,
            mode,
            force,
        } => {
            let id = resolve_chat_id(chat_id, env).map_err(ExecError::Usage)?;
            let val = client.revert_turn(&id, &turn_id, &mode, force).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let _ = writeln!(stdout, "reverted {id} turn {turn_id} ({mode})");
            }
            Ok(())
        }
        Command::MachineList => {
            let val = client.list_machines().await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                for row in val.as_array().into_iter().flatten() {
                    let id = row.get("id").and_then(Value::as_str).unwrap_or("-");
                    let name = row.get("name").and_then(Value::as_str).unwrap_or("-");
                    let status = row.get("status").and_then(Value::as_str).unwrap_or("-");
                    let _ = writeln!(stdout, "{id}\t{name}\t{status}");
                }
            }
            Ok(())
        }
        Command::MachineStatus { machine_id } => {
            let val = match machine_id {
                Some(id) => client.get_machine(&id).await?,
                None => {
                    let caps = client.capabilities().await?;
                    let machines = client.list_machines().await?;
                    json!({
                        "daemon": caps.get("daemon").cloned().unwrap_or(Value::Null),
                        "apps": caps.get("harnesses").cloned().unwrap_or(Value::Null),
                        "machines": machines,
                    })
                }
            };
            if json_mode {
                emit_json(stdout, &val);
            } else if let Some(version) = val.get("daemon").and_then(Value::as_str) {
                let apps = val
                    .get("apps")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                let machines = val
                    .get("machines")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                let _ = writeln!(
                    stdout,
                    "daemon {version} - {apps} App(s), {machines} machine(s)"
                );
            } else {
                let id = val.get("id").and_then(Value::as_str).unwrap_or("-");
                let status = val.get("status").and_then(Value::as_str).unwrap_or("-");
                let _ = writeln!(stdout, "{id}\t{status}");
            }
            Ok(())
        }
        Command::AutomationList => {
            let val = client.list_automations().await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                for row in val.as_array().into_iter().flatten() {
                    let id = row.get("id").and_then(Value::as_str).unwrap_or("-");
                    let name = row.get("name").and_then(Value::as_str).unwrap_or("-");
                    let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                    let state = if enabled { "enabled" } else { "paused" };
                    let _ = writeln!(stdout, "{id}\t{state}\t{name}");
                }
            }
            Ok(())
        }
        Command::AutomationRun { rule_id } => {
            let val = client.run_automation(&rule_id).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let _ = writeln!(stdout, "started automation {rule_id}");
            }
            Ok(())
        }
        Command::AutomationPause { rule_id, resume } => {
            let val = client.set_automation_enabled(&rule_id, resume).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let verb = if resume { "resumed" } else { "paused" };
                let _ = writeln!(stdout, "{verb} automation {rule_id}");
            }
            Ok(())
        }
        Command::Pair {
            remote,
            revoke_all,
            cancel,
            list,
        } => {
            if list {
                let val = client.pair_phones().await?;
                if json_mode {
                    emit_json(stdout, &val);
                } else {
                    render_paired_phones(stdout, &val);
                }
                return Ok(());
            }
            if cancel {
                let val = client.pair_cancel().await?;
                if json_mode {
                    emit_json(stdout, &val);
                } else {
                    let _ = writeln!(stdout, "cancelled active guest invite");
                }
                return Ok(());
            }
            if revoke_all {
                let view = client.pair_phones().await?;
                let mut revoked = Vec::new();
                for phone in view
                    .get("phones")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(id) = phone.get("id").and_then(Value::as_str) {
                        client.pair_revoke(id).await?;
                        revoked.push(id.to_string());
                    }
                }
                let final_view = client.pair_cancel().await?;
                let summary = json!({
                    "revoked": revoked,
                    "phones": final_view.get("phones").cloned().unwrap_or_else(|| json!([])),
                    "invite_active": final_view.get("invite_active").cloned().unwrap_or(json!(false)),
                });
                if json_mode {
                    emit_json(stdout, &summary);
                } else {
                    let _ = writeln!(stdout, "revoked {} guest device(s)", revoked.len());
                }
                return Ok(());
            }
            let val = client.pair_mint(remote).await?;
            if json_mode {
                emit_json(stdout, &val);
            } else if let Some(url) = val.get("url").and_then(Value::as_str) {
                let scope = if remote {
                    "remote workspace guest"
                } else {
                    "read-only guest"
                };
                // Invite key lives exclusively in the URL `#` fragment per guest.rs.
                let _ = writeln!(stdout, "Invite ({scope}): {url}");
            } else {
                emit_json(stdout, &val);
            }
            Ok(())
        }
        Command::BotsList => {
            let val = client.list_bots().await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let items = val
                    .as_array()
                    .or_else(|| val.get("bots").and_then(Value::as_array));
                for row in items.into_iter().flatten() {
                    let id = row.get("id").and_then(Value::as_str).unwrap_or("-");
                    let name = row.get("name").and_then(Value::as_str).unwrap_or("-");
                    let app = row.get("harness_id").and_then(Value::as_str).unwrap_or("-");
                    let _ = writeln!(stdout, "{id}\t{name}\t{app}");
                }
            }
            Ok(())
        }
        Command::BotsTemplates => {
            let val = client.list_bot_templates().await?;
            if json_mode {
                emit_json(stdout, &val);
            } else {
                let items = val
                    .as_array()
                    .or_else(|| val.get("templates").and_then(Value::as_array));
                for row in items.into_iter().flatten() {
                    let id = row.get("id").and_then(Value::as_str).unwrap_or("-");
                    let name = row.get("name").and_then(Value::as_str).unwrap_or("-");
                    let _ = writeln!(stdout, "{id}\t{name}");
                }
            }
            Ok(())
        }
    }
}

fn emit_json(stdout: &mut dyn Write, value: &Value) {
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = writeln!(stdout, "{text}");
    }
}

fn extract_session_id(value: &Value) -> Option<String> {
    value
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/result/id").and_then(Value::as_str))
        .or_else(|| value.get("session_id").and_then(Value::as_str))
        .map(String::from)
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

fn render_paired_phones(stdout: &mut dyn Write, val: &Value) {
    let phones = val
        .get("phones")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if phones.is_empty() {
        let _ = writeln!(stdout, "no guest devices paired");
        return;
    }
    for phone in phones {
        let id = phone.get("id").and_then(Value::as_str).unwrap_or("-");
        let name = phone.get("name").and_then(Value::as_str).unwrap_or("-");
        let scope = if phone
            .get("workspace")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            "workspace"
        } else {
            "read-only"
        };
        let _ = writeln!(stdout, "{id}\t{name}\t{scope}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::extract::{Path, Request, State};
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::{Json, Router};

    use super::*;
    use crate::config::{ENV_API_URL, ENV_TOKEN};

    type RecordedCall = (String, String, Option<String>, Option<Value>);

    #[derive(Default)]
    struct MockState {
        calls: Mutex<Vec<RecordedCall>>,
        revoked: Mutex<Vec<String>>,
    }

    fn record(
        state: &Arc<MockState>,
        method: &str,
        uri: &str,
        auth: Option<String>,
        body: Option<Value>,
    ) {
        state
            .calls
            .lock()
            .unwrap()
            .push((method.to_string(), uri.to_string(), auth, body));
    }

    fn bearer(req: &Request) -> Option<String> {
        req.headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
    }

    async fn spawn_mock_daemon() -> (String, Arc<MockState>) {
        let state = Arc::new(MockState::default());
        let app = Router::new()
            .route(
                "/healthz",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "GET", req.uri().to_string().as_str(), bearer(&req), None);
                    Json(json!({ "ok": true }))
                }),
            )
            .route(
                "/capabilities",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    let auth = bearer(&req);
                    record(&st, "GET", req.uri().to_string().as_str(), auth.clone(), None);
                    if auth.as_deref() != Some("Bearer test-secret") {
                        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
                    }
                    Json(json!({ "daemon": "0.4.0", "harnesses": [{ "id": "claude" }] }))
                        .into_response()
                }),
            )
            .route(
                "/sessions",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    let auth = bearer(&req);
                    record(&st, "GET", "/sessions", auth.clone(), None);
                    if auth.as_deref() != Some("Bearer test-secret") {
                        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
                    }
                    Json(json!([
                        { "id": "sess-1", "status": "idle", "harness": "claude", "title": "First" }
                    ]))
                    .into_response()
                })
                .post(|State(st): State<Arc<MockState>>, req: Request| async move {
                    let auth = bearer(&req);
                    let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                        .await
                        .unwrap();
                    let body: Value = serde_json::from_slice(&bytes).unwrap();
                    record(&st, "POST", "/sessions", auth.clone(), Some(body));
                    if auth.as_deref() != Some("Bearer test-secret") {
                        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
                    }
                    Json(json!({ "id": "sess-new", "status": "idle" })).into_response()
                }),
            )
            .route(
                "/sessions/{id}/prompts",
                post(
                    |State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                        let auth = bearer(&req);
                        let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                            .await
                            .unwrap();
                        let body: Value = serde_json::from_slice(&bytes).unwrap();
                        record(&st, "POST", &format!("/sessions/{id}/prompts"), auth, Some(body));
                        Json(json!({ "ok": true, "session_id": id }))
                    },
                ),
            )
            .route(
                "/sessions/{id}/events",
                get(
                    |State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                        let uri = req.uri().to_string();
                        record(&st, "GET", &uri, bearer(&req), None);
                        let sse = format!(
                            ": ping\n\nid: 1\nevent: delta\ndata: {{\"seq\":1,\"session\":\"{id}\",\"payload\":{{\"type\":\"text_delta\",\"text\":\"hello\"}}}}\n\nid: 2\ndata: {{\"seq\":2,\"payload\":{{\"type\":\"turn_completed\"}}}}\n\n"
                        );
                        (
                            [(header::CONTENT_TYPE, "text/event-stream")],
                            sse,
                        )
                    },
                ),
            )
            .route(
                "/sessions/{id}/stop",
                post(
                    |State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                        let auth = bearer(&req);
                        let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                            .await
                            .unwrap();
                        let body: Value = serde_json::from_slice(&bytes).unwrap();
                        record(&st, "POST", &format!("/sessions/{id}/stop"), auth, Some(body));
                        Json(json!({ "id": id, "status": "stopped" }))
                    },
                ),
            )
            .route(
                "/sessions/{id}/fork",
                post(
                    |State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                        let auth = bearer(&req);
                        let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                            .await
                            .unwrap();
                        let body: Value = serde_json::from_slice(&bytes).unwrap();
                        record(&st, "POST", &format!("/sessions/{id}/fork"), auth, Some(body));
                        Json(json!({ "id": "sess-forked" }))
                    },
                ),
            )
            .route(
                "/sessions/{id}/turns/{turn_id}/revert",
                post(
                    |State(st): State<Arc<MockState>>,
                     Path((id, turn_id)): Path<(String, String)>,
                     req: Request| async move {
                        let auth = bearer(&req);
                        let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                            .await
                            .unwrap();
                        let body: Value = serde_json::from_slice(&bytes).unwrap();
                        let force = body.get("force").and_then(Value::as_bool).unwrap_or(false);
                        record(
                            &st,
                            "POST",
                            &format!("/sessions/{id}/turns/{turn_id}/revert"),
                            auth,
                            Some(body),
                        );
                        if !force {
                            return (
                                StatusCode::CONFLICT,
                                Json(json!({
                                    "error": "working tree modified since turn",
                                    "code": "dirty_since_turn",
                                    "modified_paths": ["src/lib.rs"]
                                })),
                            )
                                .into_response();
                        }
                        Json(json!({ "ok": true })).into_response()
                    },
                ),
            )
            .route(
                "/machines",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "GET", "/machines", bearer(&req), None);
                    Json(json!([{ "id": "m-1", "name": "workstation", "status": "online" }]))
                }),
            )
            .route(
                "/machines/{id}",
                get(|State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                    record(&st, "GET", &format!("/machines/{id}"), bearer(&req), None);
                    if id == "missing" {
                        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" })))
                            .into_response();
                    }
                    Json(json!({ "id": id, "status": "online" })).into_response()
                }),
            )
            .route(
                "/automations",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "GET", "/automations", bearer(&req), None);
                    Json(json!([{ "id": "r-1", "name": "Morning check", "enabled": true }]))
                }),
            )
            .route(
                "/automations/{id}/run",
                post(|State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                    let auth = bearer(&req);
                    let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                        .await
                        .unwrap();
                    let body: Value = serde_json::from_slice(&bytes).unwrap();
                    record(&st, "POST", &format!("/automations/{id}/run"), auth, Some(body));
                    Json(json!({ "ok": true }))
                }),
            )
            .route(
                "/automations/{id}/enabled",
                post(|State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                    let auth = bearer(&req);
                    let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                        .await
                        .unwrap();
                    let body: Value = serde_json::from_slice(&bytes).unwrap();
                    record(
                        &st,
                        "POST",
                        &format!("/automations/{id}/enabled"),
                        auth,
                        Some(body),
                    );
                    Json(json!({ "ok": true }))
                }),
            )
            .route(
                "/pairing/code",
                post(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "POST", "/pairing/code", bearer(&req), None);
                    Json(json!({
                        "url": "https://moreweb.space/g/room1#fragSecretKey",
                        "invite_active": true,
                        "phones": []
                    }))
                }),
            )
            .route(
                "/pairing/workspace-code",
                post(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "POST", "/pairing/workspace-code", bearer(&req), None);
                    Json(json!({
                        "url": "https://moreweb.space/g/room2#wsFragSecret",
                        "invite_active": true,
                        "phones": []
                    }))
                }),
            )
            .route(
                "/pairing/phones",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "GET", "/pairing/phones", bearer(&req), None);
                    Json(json!({
                        "phones": [
                            { "id": "phone-a", "name": "Pixel", "workspace": false },
                            { "id": "phone-b", "name": "iPhone", "workspace": true }
                        ],
                        "invite_active": true
                    }))
                }),
            )
            .route(
                "/pairing/phones/{id}/revoke",
                post(|State(st): State<Arc<MockState>>, Path(id): Path<String>, req: Request| async move {
                    record(&st, "POST", &format!("/pairing/phones/{id}/revoke"), bearer(&req), None);
                    st.revoked.lock().unwrap().push(id);
                    Json(json!({ "phones": [] }))
                }),
            )
            .route(
                "/pairing/cancel",
                post(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "POST", "/pairing/cancel", bearer(&req), None);
                    Json(json!({ "phones": [], "invite_active": false }))
                }),
            )
            .route(
                "/bots",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "GET", "/bots", bearer(&req), None);
                    Json(json!([{ "id": "pr-bot", "name": "PR Reviewer", "harness_id": "claude" }]))
                }),
            )
            .route(
                "/bots/templates",
                get(|State(st): State<Arc<MockState>>, req: Request| async move {
                    record(&st, "GET", "/bots/templates", bearer(&req), None);
                    Json(json!([{ "id": "pr-reviewer", "name": "PR Reviewer" }]))
                }),
            )
            .with_state(Arc::clone(&state));

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://127.0.0.1:{}", addr.port()), state)
    }

    async fn run_cmd(args: &[&str], env: &EnvLookup) -> (u8, String, String) {
        let vec: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(&vec, env, &mut out, &mut err).await;
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn parser_rejects_bad_usage_and_conflicting_pair_flags() {
        assert!(parse_args(&["unknown".into()]).is_err());
        assert!(parse_args(&["chat".into(), "new".into()]).is_err());
        assert!(
            parse_args(&[
                "chat".into(),
                "revert".into(),
                "--turn".into(),
                "1".into(),
                "--mode".into(),
                "bad".into()
            ])
            .is_err()
        );
        assert!(parse_args(&["pair".into(), "--remote".into(), "--revoke-all".into()]).is_err());
    }

    #[tokio::test]
    async fn loopback_cli_covers_all_subcommands_headers_env_fallback_and_exit_codes() {
        let (url, state) = spawn_mock_daemon().await;
        let env = EnvLookup::from_pairs([
            (ENV_API_URL, url.as_str()),
            (ENV_TOKEN, "test-secret"),
            (ENV_CHAT_ID, "env-chat-99"),
        ]);

        // 1. health works without sending Authorization header
        let no_tok_env = EnvLookup::from_pairs([(ENV_API_URL, url.as_str())]);
        let (code, out, err) = run_cmd(&["health", "--json"], &no_tok_env).await;
        assert_eq!(code, 0, "stderr={err}");
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(state.calls.lock().unwrap().last().unwrap().2, None);

        // 2. chat list & new + prompt
        let (code, out, _) = run_cmd(&["chat", "list", "--json"], &env).await;
        assert_eq!(code, 0);
        let list: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(list[0]["id"], "sess-1");

        let (code, out, _) = run_cmd(
            &[
                "chat",
                "new",
                "--app",
                "claude",
                "--workspace",
                "/repo",
                "--prompt",
                "hello",
                "--json",
            ],
            &env,
        )
        .await;
        assert_eq!(code, 0);
        let created: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(created["session"]["id"], "sess-new");
        assert_eq!(created["prompt"]["session_id"], "sess-new");

        // 3. chat send/stop/fork/revert use OPENREMOTE_CHAT_ID fallback
        let (code, _, _) = run_cmd(&["chat", "send", "ping from env"], &env).await;
        assert_eq!(code, 0);
        assert_eq!(
            state.calls.lock().unwrap().last().unwrap().1,
            "/sessions/env-chat-99/prompts"
        );

        let (code, out, _) = run_cmd(
            &["chat", "tail", "--after", "0", "--limit", "2", "--json"],
            &env,
        )
        .await;
        assert_eq!(code, 0);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        let first_ev: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first_ev["seq"], 1);
        assert_eq!(first_ev["session"], "env-chat-99");

        let (code, _, _) = run_cmd(&["chat", "stop"], &env).await;
        assert_eq!(code, 0);

        let (code, out, _) = run_cmd(&["chat", "fork", "--before", "msg-5"], &env).await;
        assert_eq!(code, 0);
        assert_eq!(out.trim(), "sess-forked");

        // 409 conflict maps to exit code 5; --force succeeds with 0
        let (code, out, _) = run_cmd(&["chat", "revert", "--turn", "t-1", "--json"], &env).await;
        assert_eq!(code, 5);
        let conflict: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(conflict["status"], 409);

        let (code, _, _) = run_cmd(
            &[
                "chat",
                "revert",
                "--turn",
                "t-1",
                "--mode",
                "files_and_rewind",
                "--force",
            ],
            &env,
        )
        .await;
        assert_eq!(code, 0);

        // 4. machine list, status, and 404 -> exit code 4
        let (code, out, _) = run_cmd(&["machine", "list", "--json"], &env).await;
        assert_eq!(code, 0);
        assert!(out.contains("workstation"));

        let (code, out, _) = run_cmd(&["machine", "status", "--json"], &env).await;
        assert_eq!(code, 0);
        let status: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(status["daemon"], "0.4.0");

        let (code, _, _) = run_cmd(&["machine", "status", "missing"], &env).await;
        assert_eq!(code, 4);

        // 5. automation list, run, pause
        let (code, _, _) = run_cmd(&["automation", "list"], &env).await;
        assert_eq!(code, 0);
        let (code, _, _) = run_cmd(&["automation", "run", "r-1"], &env).await;
        assert_eq!(code, 0);
        let (code, _, _) = run_cmd(&["automation", "pause", "r-1"], &env).await;
        assert_eq!(code, 0);
        let last_body = state
            .calls
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .3
            .clone()
            .unwrap();
        assert_eq!(last_body["enabled"], false);

        // 6. guest.rs pairing routes: default, --remote, --revoke-all
        let (code, out, _) = run_cmd(&["pair"], &env).await;
        assert_eq!(code, 0);
        assert!(out.contains("#fragSecretKey"));
        let (code, out, _) = run_cmd(&["pair", "--remote", "--json"], &env).await;
        assert_eq!(code, 0);
        let ws: Value = serde_json::from_str(&out).unwrap();
        assert!(ws["url"].as_str().unwrap().contains("#wsFragSecret"));

        let (code, out, _) = run_cmd(&["pair", "--revoke-all", "--json"], &env).await;
        assert_eq!(code, 0);
        let rev: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(rev["revoked"], json!(["phone-a", "phone-b"]));
        assert_eq!(*state.revoked.lock().unwrap(), vec!["phone-a", "phone-b"]);

        // 7. bots list & templates
        let (code, out, _) = run_cmd(&["bots", "list", "--json"], &env).await;
        assert_eq!(code, 0);
        assert!(out.contains("pr-bot"));
        let (code, out, _) = run_cmd(&["bots", "templates", "--json"], &env).await;
        assert_eq!(code, 0);
        assert!(out.contains("pr-reviewer"));

        // 8. 401 unauthorized maps to exit code 3
        let bad_tok_env =
            EnvLookup::from_pairs([(ENV_API_URL, url.as_str()), (ENV_TOKEN, "wrong-token")]);
        let (code, _, _) = run_cmd(&["chat", "list"], &bad_tok_env).await;
        assert_eq!(code, 3);

        // 9. Usage error maps to exit code 2
        let (code, _, _) = run_cmd(&["bogus-command"], &env).await;
        assert_eq!(code, 2);
    }
}
