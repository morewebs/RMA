//! GitHub adapter, built-in browser, agent teams, guest pairing, push
//! notifications, raw `api` escape hatch, and shell completion generation.

use clap::{Args, Subcommand};
use http::Method;
use serde_json::{Value, json};

use crate::format::{CommandOutput, load_json_input, render_table, truncate_chars};
use crate::resolve::resolve_chat_id;

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

// ---- GitHub ----

#[derive(Subcommand, Debug, Clone)]
pub enum GithubCommand {
    /// List GitHub issues via the daemon's `gh` adapter.
    Issues {
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// List GitHub pull requests.
    Prs {
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Inspect CI checks for a pull request.
    PrChecks {
        number: u64,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        logs: bool,
    },
    /// List review comments for a pull request.
    PrComments {
        number: u64,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
    },
    /// Generate a fix prompt for a pull request's failing checks or review comments.
    PrFixPrompt {
        number: u64,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        pr_title: Option<String>,
        #[arg(long)]
        no_logs: bool,
    },
}

impl GithubCommand {
    pub fn meta(&self) -> CommandMeta {
        CommandMeta::new(Domain::Github, AccessKind::Read)
    }
}

pub async fn run_github(cmd: GithubCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        GithubCommand::Issues {
            repo,
            cwd,
            state,
            label,
            limit,
        } => {
            let val = ctx
                .client
                .github_issues(
                    repo.as_deref(),
                    cwd.as_deref(),
                    state.as_deref(),
                    label.as_deref(),
                    limit,
                )
                .await?;
            let rows: Vec<Vec<String>> = val
                .get("issues")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|i| {
                    vec![
                        format!("#{}", i.get("number").and_then(Value::as_u64).unwrap_or(0)),
                        i.get("state")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        truncate_chars(i.get("title").and_then(Value::as_str).unwrap_or(""), 70),
                    ]
                })
                .collect();
            let human = render_table(&["NUM", "STATE", "TITLE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        GithubCommand::Prs {
            repo,
            cwd,
            state,
            limit,
        } => {
            let val = ctx
                .client
                .github_prs(repo.as_deref(), cwd.as_deref(), state.as_deref(), limit)
                .await?;
            let rows: Vec<Vec<String>> = val
                .get("prs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|p| {
                    vec![
                        format!("#{}", p.get("number").and_then(Value::as_u64).unwrap_or(0)),
                        p.get("state")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        truncate_chars(p.get("title").and_then(Value::as_str).unwrap_or(""), 70),
                    ]
                })
                .collect();
            let human = render_table(&["NUM", "STATE", "TITLE"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        GithubCommand::PrChecks {
            number,
            repo,
            cwd,
            logs,
        } => Ok(CommandOutput::new(
            ctx.client
                .github_pr_checks(number, repo.as_deref(), cwd.as_deref(), logs)
                .await?,
        )),
        GithubCommand::PrComments { number, repo, cwd } => Ok(CommandOutput::new(
            ctx.client
                .github_pr_comments(number, repo.as_deref(), cwd.as_deref())
                .await?,
        )),
        GithubCommand::PrFixPrompt {
            number,
            repo,
            cwd,
            kind,
            pr_title,
            no_logs,
        } => {
            let mut body = json!({ "include_logs": !no_logs });
            if let Some(v) = repo {
                body["repo"] = Value::String(v);
            }
            if let Some(v) = cwd {
                body["cwd"] = Value::String(v);
            }
            if let Some(v) = kind {
                body["kind"] = Value::String(v);
            }
            if let Some(v) = pr_title {
                body["pr_title"] = Value::String(v);
            }
            let val = ctx.client.github_pr_fix_prompt(number, body).await?;
            let prompt = val
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(CommandOutput::new(val).with_human(prompt))
        }
    }
}

// ---- Built-in Browser ----

#[derive(Subcommand, Debug, Clone)]
pub enum BrowserCommand {
    /// Inspect built-in browser state, tabs, downloads, bookmarks, and settings.
    State,
    /// Query built-in browser history.
    History {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        before: Option<i64>,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// List browser bookmarks.
    Bookmarks,
    /// Save a browser bookmark from JSON.
    BookmarkSave {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Remove a browser bookmark by ID.
    BookmarkRemove { id: String },
    /// List live browser automation tools exposed by the GUI host.
    Tools,
    /// Invoke a built-in browser tool in the context of a chat (requires RMA GUI host).
    Call {
        #[arg(long)]
        chat: String,
        tool: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Inspect adblock status.
    Adblock,
}

impl BrowserCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::State | Self::History { .. } | Self::Bookmarks | Self::Tools | Self::Adblock => {
                AccessKind::Read
            }
            Self::BookmarkSave { .. } | Self::BookmarkRemove { .. } | Self::Call { .. } => {
                AccessKind::Write
            }
        };
        CommandMeta::new(Domain::Browser, access)
    }
}

pub async fn run_browser(
    cmd: BrowserCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        BrowserCommand::State => {
            let val = ctx.client.browser_state().await?;
            let connected = val
                .pointer("/status/connected")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let tabs = val
                .get("tabs")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            let human = if connected {
                format!("browser connected ({tabs} tab(s))")
            } else {
                "browser not hosted (open the RMA desktop app for live browser tabs)".to_string()
            };
            Ok(CommandOutput::new(val).with_human(human))
        }
        BrowserCommand::History {
            query,
            before,
            limit,
        } => Ok(CommandOutput::new(
            ctx.client
                .browser_history(query.as_deref(), before, limit)
                .await?,
        )),
        BrowserCommand::Bookmarks => Ok(CommandOutput::new(ctx.client.browser_bookmarks().await?)),
        BrowserCommand::BookmarkSave { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.browser_save_bookmark(body).await?,
            ))
        }
        BrowserCommand::BookmarkRemove { id } => Ok(CommandOutput::new(
            ctx.client.browser_remove_bookmark(&id).await?,
        )),
        BrowserCommand::Tools => {
            let val = ctx.client.browser_tools().await?;
            let count = val
                .get("tools")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            let human = if count == 0 {
                "no live browser tools (start the RMA desktop GUI to host the built-in browser)"
                    .to_string()
            } else {
                format!("{count} browser tool(s) available")
            };
            Ok(CommandOutput::new(val).with_human(human))
        }
        BrowserCommand::Call {
            chat,
            tool,
            json_body,
            file,
        } => {
            let chat_id = resolve_chat_id(&ctx.client, &chat).await?;
            let args = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .unwrap_or_else(|| json!({}));
            Ok(CommandOutput::new(
                ctx.client.browser_call(&chat_id, &tool, args).await?,
            ))
        }
        BrowserCommand::Adblock => Ok(CommandOutput::new(
            ctx.client.get("/browser/adblock").await?,
        )),
    }
}

// ---- Guest Pairing ----

#[derive(Args, Debug, Clone)]
pub struct PairArgs {
    /// Mint a remote workspace guest invite (instead of read-only).
    #[arg(long)]
    pub remote: bool,
    /// Revoke all paired guest devices and cancel any active invite.
    #[arg(long)]
    pub revoke_all: bool,
    /// Revoke one paired guest device by ID.
    #[arg(long)]
    pub revoke: Option<String>,
    /// Cancel any active guest invite.
    #[arg(long)]
    pub cancel: bool,
    /// List paired guest devices.
    #[arg(long)]
    pub list: bool,
}

impl PairArgs {
    pub fn meta(&self) -> CommandMeta {
        let access = if self.list {
            AccessKind::Read
        } else {
            AccessKind::Control
        };
        CommandMeta::new(Domain::Pairing, access)
    }
}

pub async fn run_pair(args: PairArgs, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let actions = usize::from(args.revoke_all)
        + usize::from(args.revoke.is_some())
        + usize::from(args.cancel)
        + usize::from(args.list);
    if actions > 1 || (args.remote && actions > 0) {
        return Err(ExecError::Usage(
            "pair flags --remote, --revoke-all, --revoke, --cancel, and --list are mutually exclusive"
                .into(),
        ));
    }

    if args.list {
        let val = ctx.client.pair_phones().await?;
        let rows: Vec<Vec<String>> = val
            .get("phones")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| {
                let scope = if p.get("workspace").and_then(Value::as_bool) == Some(true) {
                    "workspace"
                } else {
                    "read-only"
                };
                vec![
                    p.get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("-")
                        .to_string(),
                    p.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("-")
                        .to_string(),
                    scope.to_string(),
                ]
            })
            .collect();
        let human = if rows.is_empty() {
            "no paired guest devices".to_string()
        } else {
            render_table(&["ID", "NAME", "ACCESS"], &rows, ctx.is_tty)
        };
        return Ok(CommandOutput::new(val).with_human(human));
    }

    if args.cancel {
        let val = ctx.client.pair_cancel().await?;
        return Ok(CommandOutput::new(val).with_human("cancelled active guest invite"));
    }

    if let Some(phone_id) = args.revoke {
        let val = ctx.client.pair_revoke(&phone_id).await?;
        return Ok(CommandOutput::new(val).with_human(format!("revoked guest {phone_id}")));
    }

    if args.revoke_all {
        let view = ctx.client.pair_phones().await?;
        let mut revoked = Vec::new();
        for phone in view
            .get("phones")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(id) = phone.get("id").and_then(Value::as_str) {
                ctx.client.pair_revoke(id).await?;
                revoked.push(id.to_string());
            }
        }
        let final_view = ctx.client.pair_cancel().await?;
        let summary = json!({
            "revoked": revoked,
            "phones": final_view.get("phones").cloned().unwrap_or_else(|| json!([])),
            "invite_active": final_view.get("invite_active").cloned().unwrap_or(json!(false)),
        });
        let count = summary["revoked"].as_array().map(Vec::len).unwrap_or(0);
        return Ok(
            CommandOutput::new(summary).with_human(format!("revoked {count} guest device(s)"))
        );
    }

    let val = ctx.client.pair_mint(args.remote).await?;
    let human = if let Some(url) = val.get("url").and_then(Value::as_str) {
        let scope = if args.remote {
            "remote workspace guest"
        } else {
            "read-only guest"
        };
        format!("Invite ({scope}): {url}")
    } else {
        serde_json::to_string_pretty(&val).unwrap_or_default()
    };
    Ok(CommandOutput::new(val).with_human(human))
}

// ---- Push Notifications ----

#[derive(Subcommand, Debug, Clone)]
pub enum PushCommand {
    /// List registered push subscriptions.
    Subscriptions,
    /// Register a push subscription from JSON.
    Subscribe {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Delete a push subscription by ID.
    Unsubscribe { id: String },
    /// Read the push notification trigger policy.
    PolicyGet,
    /// Update the push notification trigger policy from JSON.
    PolicySet {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Send a test encrypted push notification preview.
    Test {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
}

impl PushCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::Subscriptions | Self::PolicyGet => AccessKind::Read,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::Push, access)
    }
}

pub async fn run_push(cmd: PushCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        PushCommand::Subscriptions => {
            Ok(CommandOutput::new(ctx.client.push_subscriptions().await?))
        }
        PushCommand::Subscribe { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(ctx.client.push_register(body).await?))
        }
        PushCommand::Unsubscribe { id } => {
            let val = ctx.client.push_delete(&id).await?;
            Ok(CommandOutput::new(val).with_human(format!("deleted push subscription {id}")))
        }
        PushCommand::PolicyGet => Ok(CommandOutput::new(ctx.client.push_policy_get().await?)),
        PushCommand::PolicySet { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(ctx.client.push_policy_set(body).await?))
        }
        PushCommand::Test { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .unwrap_or_else(|| json!({}));
            Ok(CommandOutput::new(ctx.client.push_test(body).await?))
        }
    }
}

// ---- Raw API Escape Hatch ----

#[derive(Args, Debug, Clone)]
pub struct ApiArgs {
    /// HTTP method (GET, POST, PUT, PATCH, DELETE).
    pub method: String,
    /// Daemon route path (e.g. /capabilities or /sessions).
    pub path: String,
    /// Inline JSON request body (or '-' to read JSON from stdin).
    #[arg(long)]
    pub body: Option<String>,
    /// File path containing JSON request body (or '-' for stdin).
    #[arg(long)]
    pub body_file: Option<String>,
    /// Omit Bearer authorization header.
    #[arg(long)]
    pub no_auth: bool,
}

/// Whether a call to `route` answers a permission request or a question.
fn answers(route: &str) -> bool {
    let parts: Vec<&str> = route.split('/').filter(|part| !part.is_empty()).collect();
    matches!(
        parts.as_slice(),
        ["decisions", _, "answer"]
            | ["approvals", _, "decide"]
            | ["bots", _, "questions", _, "respond" | "dismiss"]
    )
}

impl ApiArgs {
    /// The route this calls, to judge it by: lowercase, with a leading slash,
    /// and without escapes, a query or the device it goes to.
    pub fn route(&self) -> String {
        let mut path = self.path.clone();
        // An escape can hide another. Each round is shorter than the last.
        loop {
            let plain = unescaped(&path);
            if plain == path {
                break;
            }
            path = plain;
        }
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let path = path.trim_start_matches('/').to_ascii_lowercase();
        let local = path
            .strip_prefix("devices/")
            .and_then(|rest| rest.split_once('/'))
            .map_or(path.as_str(), |(_, local)| local);
        format!("/{local}")
    }

    pub fn meta(&self) -> CommandMeta {
        let route = self.route();
        let access = if self.method.eq_ignore_ascii_case("GET")
            || self.method.eq_ignore_ascii_case("HEAD")
        {
            AccessKind::Read
        } else if answers(&route) {
            AccessKind::Approval
        } else if self.method.eq_ignore_ascii_case("DELETE") || route.starts_with("/daemon/") {
            AccessKind::Control
        } else {
            AccessKind::Write
        };
        CommandMeta::new(Domain::Api, access)
    }
}

fn unescaped(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .filter(|pair| pair.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub async fn run_api(args: ApiArgs, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let method: Method = args
        .method
        .to_ascii_uppercase()
        .parse()
        .map_err(|_| ExecError::Usage(format!("invalid HTTP method '{}'", args.method)))?;
    let body = load_json_input(args.body.as_deref(), args.body_file.as_deref())
        .map_err(ExecError::Usage)?;
    let val = ctx
        .client
        .raw_request(method, &args.path, body, !args.no_auth)
        .await?;
    Ok(CommandOutput::new(val))
}

// ---- Shell Completions ----

#[derive(Args, Debug, Clone)]
pub struct CompletionsArgs {
    /// Target shell (bash, zsh, fish, powershell, elvish).
    pub shell: clap_complete::Shell,
}
