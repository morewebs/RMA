//! Daemon lifecycle, health, capabilities, redacted diagnostics, state backup,
//! OpenAPI spec, notices, and receipt inspection commands.

use clap::Subcommand;
use serde_json::{Value, json};

use crate::config::{
    CliConfig, DaemonStartOutcome, EnvLookup, ResolveOptions, discover_daemon_binary,
    probe_healthz, read_instance_info, read_port_number, start_local_daemon,
};
use crate::format::{CommandOutput, render_table};

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

#[derive(Subcommand, Debug, Clone)]
pub enum DaemonCommand {
    /// Start a standalone local RMA daemon (`openremote-daemon serve`) if none is running.
    Start,
    /// Ensure a local daemon is running and print its connection info.
    Ensure,
    /// Inspect local daemon status, mode (`desktop`/`serve`/`agent`), PID, and uptime.
    Status,
    /// Gracefully stop a running standalone daemon (pass `--force` for desktop/agent daemons).
    Stop {
        /// Force-stop even when managed by the desktop window or agent service.
        #[arg(long)]
        force: bool,
        /// Optional shutdown reason recorded in daemon logs.
        #[arg(long, default_value = "cli_stop")]
        reason: String,
    },
    /// Show resolved data directory, port/token file locations, and daemon binary path.
    Info,
}

impl DaemonCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::Status | Self::Info => AccessKind::Read,
            Self::Start | Self::Ensure | Self::Stop { .. } => AccessKind::Control,
        };
        CommandMeta::new(Domain::Daemon, access)
    }
}

/// Handle `rma-cli daemon ...` without requiring a pre-existing running daemon.
pub async fn run_daemon_command(
    cmd: DaemonCommand,
    url_override: Option<&str>,
    token_override: Option<&str>,
    data_dir_override: Option<&std::path::Path>,
    env: &EnvLookup,
    is_tty: bool,
) -> Result<CommandOutput, ExecError> {
    let data_dir = data_dir_override
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| env.default_data_dir());

    match cmd {
        DaemonCommand::Info => {
            let port = read_port_number(&data_dir);
            let instance = read_instance_info(&data_dir);
            let bin = discover_daemon_binary(env);
            let alive = match port {
                Some(p) => probe_healthz("127.0.0.1", p, "").await,
                None => false,
            };
            let data = json!({
                "data_dir": data_dir.display().to_string(),
                "port": port,
                "alive": alive,
                "instance": instance,
                "daemon_binary": bin.as_ref().map(|p| p.display().to_string()),
                "token_present": data_dir.join(crate::config::TOKEN_FILE).is_file(),
            });
            let human = format!(
                "data_dir: {}\nport:     {}\nalive:    {}\nbinary:   {}",
                data_dir.display(),
                port.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                alive,
                bin.as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "(not found)".into()),
            );
            Ok(CommandOutput::new(data).with_human(human))
        }
        DaemonCommand::Start | DaemonCommand::Ensure => {
            let opts = ResolveOptions {
                url: url_override,
                token: token_override,
                data_dir: Some(&data_dir),
                require_token: true,
                autostart: true,
            };
            let (cfg, outcome) = CliConfig::resolve_or_autostart(opts, env)
                .await
                .map_err(ExecError::Config)?;
            let client = crate::client::DaemonClient::new(cfg.clone());
            let status = client.daemon_status().await.ok();
            let data = json!({
                "outcome": outcome,
                "url": cfg.base_url,
                "port": cfg.port,
                "data_dir": cfg.data_dir.display().to_string(),
                "status": status,
            });
            let verb = match outcome {
                DaemonStartOutcome::AlreadyRunning => "already running",
                DaemonStartOutcome::Started => "started",
            };
            Ok(CommandOutput::new(data)
                .with_human(format!("RMA daemon {verb} at {}", cfg.base_url))
                .with_quiet(cfg.base_url))
        }
        DaemonCommand::Status => {
            let cfg = CliConfig::resolve(url_override, token_override, Some(&data_dir), env, true);
            match cfg {
                Ok(cfg) => {
                    let client = crate::client::DaemonClient::new(cfg.clone());
                    let health = client.health().await;
                    if health.is_err() {
                        let data = json!({
                            "running": false,
                            "url": cfg.base_url,
                            "data_dir": cfg.data_dir.display().to_string(),
                        });
                        return Ok(CommandOutput::new(data)
                            .with_human(format!("stopped (stale port at {})", cfg.base_url))
                            .with_quiet("stopped"));
                    }
                    let status = client.daemon_status().await.ok();
                    let caps = client.capabilities().await.ok();
                    let mode = status
                        .as_ref()
                        .and_then(|s| s.get("mode"))
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let version = status
                        .as_ref()
                        .and_then(|s| s.get("version"))
                        .and_then(Value::as_str)
                        .or_else(|| {
                            caps.as_ref()
                                .and_then(|c| c.get("daemon"))
                                .and_then(Value::as_str)
                        })
                        .unwrap_or("unknown");
                    let pid = status
                        .as_ref()
                        .and_then(|s| s.get("pid"))
                        .and_then(Value::as_u64);
                    let browser_hosted = status
                        .as_ref()
                        .and_then(|s| s.get("browser_hosted"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let data = json!({
                        "running": true,
                        "url": cfg.base_url,
                        "version": version,
                        "mode": mode,
                        "pid": pid,
                        "browser_hosted": browser_hosted,
                        "data_dir": cfg.data_dir.display().to_string(),
                        "status": status,
                    });
                    let rows = vec![vec![
                        "running".into(),
                        mode.into(),
                        version.into(),
                        pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                        cfg.base_url.clone(),
                        if browser_hosted { "yes" } else { "no" }.into(),
                    ]];
                    let human = render_table(
                        &["STATE", "MODE", "VERSION", "PID", "URL", "BROWSER"],
                        &rows,
                        is_tty,
                    );
                    Ok(CommandOutput::new(data)
                        .with_human(human)
                        .with_quiet("running"))
                }
                Err(_) => {
                    let data = json!({
                        "running": false,
                        "data_dir": data_dir.display().to_string(),
                    });
                    Ok(CommandOutput::new(data)
                        .with_human("stopped")
                        .with_quiet("stopped"))
                }
            }
        }
        DaemonCommand::Stop { force, reason } => {
            let cfg = CliConfig::resolve(url_override, token_override, Some(&data_dir), env, true)
                .map_err(ExecError::Config)?;
            let client = crate::client::DaemonClient::new(cfg.clone());
            let resp = client.daemon_shutdown(&reason, force).await?;
            Ok(CommandOutput::new(resp)
                .with_human(format!("stopping RMA daemon at {}", cfg.base_url))
                .with_quiet("stopping"))
        }
    }
}

pub async fn run_health(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let val = ctx.client.health().await?;
    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let label = if ok { "ok" } else { "unhealthy" };
    Ok(CommandOutput::new(val).with_human(label).with_quiet(label))
}

pub async fn run_status(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let (daemon, caps, chats, devices) = tokio::join!(
        ctx.client.daemon_status(),
        ctx.client.capabilities(),
        ctx.client.list_chats(),
        ctx.client.list_cloud_devices(),
    );
    let caps = caps?;
    let daemon_val = daemon.ok();
    let chats_val = chats.unwrap_or_else(|_| json!([]));
    let devices_val = devices.unwrap_or_else(|_| json!({ "devices": [] }));
    let chat_count = chats_val.as_array().map(Vec::len).unwrap_or(0);
    let harness_count = caps
        .get("harnesses")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let available_harnesses = caps
        .get("harnesses")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|h| h.get("available").and_then(Value::as_bool) == Some(true))
                .count()
        })
        .unwrap_or(0);
    let device_count = devices_val
        .get("devices")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let version = caps
        .get("daemon")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let mode = daemon_val
        .as_ref()
        .and_then(|d| d.get("mode"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let cfg = ctx.client.config_snapshot().await;
    let data = json!({
        "url": cfg.base_url,
        "version": version,
        "mode": mode,
        "daemon": daemon_val,
        "harnesses_available": available_harnesses,
        "harnesses_total": harness_count,
        "chats": chat_count,
        "cloud_devices": device_count,
    });
    let human = format!(
        "RMA daemon {version} ({mode}) at {}\nApps: {available_harnesses}/{harness_count} available | Chats: {chat_count} | Cloud devices: {device_count}",
        cfg.base_url
    );
    Ok(CommandOutput::new(data).with_human(human))
}

pub async fn run_capabilities(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let val = ctx.client.capabilities().await?;
    let rows: Vec<Vec<String>> = val
        .get("harnesses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|h| {
            vec![
                h.get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_string(),
                h.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_string(),
                if h.get("available").and_then(Value::as_bool) == Some(true) {
                    "available"
                } else {
                    "missing"
                }
                .to_string(),
                h.get("version")
                    .and_then(Value::as_str)
                    .unwrap_or("-")
                    .to_string(),
                match h.get("signed_in").and_then(Value::as_bool) {
                    Some(true) => "signed_in",
                    Some(false) => "signed_out",
                    None => "-",
                }
                .to_string(),
            ]
        })
        .collect();
    let human = render_table(
        &["ID", "NAME", "STATUS", "VERSION", "AUTH"],
        &rows,
        ctx.is_tty,
    );
    Ok(CommandOutput::new(val).with_human(human))
}

pub async fn run_diagnostics(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let val = ctx.client.diagnostics().await?;
    Ok(CommandOutput::new(val))
}

pub async fn run_backup(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let val = ctx.client.backup_state().await?;
    let ver = val
        .get("schema_version")
        .and_then(Value::as_u64)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "?".into());
    Ok(CommandOutput::new(val).with_human(format!("state backed up (schema v{ver})")))
}

pub async fn run_openapi(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let val = ctx.client.openapi().await?;
    Ok(CommandOutput::new(val))
}

pub async fn run_receipt(
    ctx: &ExecContext,
    request_id: String,
) -> Result<CommandOutput, ExecError> {
    let val = ctx.client.get_receipt(&request_id).await?;
    let status = val
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    Ok(CommandOutput::new(val)
        .with_human(format!("{request_id}\t{status}"))
        .with_quiet(status))
}

pub async fn run_notices(ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    let text = ctx.client.notices().await?;
    Ok(CommandOutput::new(json!({ "text": text })).with_human(text))
}

/// Ensure a local daemon is started for tests or commands that explicitly ask.
#[allow(dead_code)]
pub async fn ensure_local(data_dir: &std::path::Path, env: &EnvLookup) -> Result<u16, ExecError> {
    start_local_daemon(data_dir, env)
        .await
        .map_err(ExecError::Config)
}
