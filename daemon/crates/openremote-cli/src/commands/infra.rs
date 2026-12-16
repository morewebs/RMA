//! Cloud mesh devices, Cloud sign-in/trust/teams/enroll, local/SSH machines,
//! Apps/harnesses & managed accounts, ACP harnesses, custom model endpoints,
//! and registered project folders.

use clap::Subcommand;
use http::Method;
use serde_json::{Value, json};

use crate::format::{CommandOutput, load_json_input, render_table};
use crate::resolve::{resolve_device_id, resolve_machine_id, resolve_project_id};

use super::{AccessKind, CommandMeta, Domain, ExecContext, ExecError};

// ---- Cloud mesh devices ----

#[derive(Subcommand, Debug, Clone)]
pub enum DeviceCommand {
    /// List linked OpenRemote Cloud devices and online mesh status.
    List,
    /// Change a device's kind (`desktop` or `machine`).
    SetKind {
        /// Device UUID, prefix, or name.
        device: String,
        /// Target kind (`desktop` or `machine`).
        kind: String,
    },
    /// Remove a device from your OpenRemote Cloud account.
    Remove {
        /// Device UUID, prefix, or name.
        device: String,
    },
}

impl DeviceCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List => AccessKind::Read,
            Self::SetKind { .. } | Self::Remove { .. } => AccessKind::Control,
        };
        CommandMeta::new(Domain::Devices, access)
    }
}

pub async fn run_device(cmd: DeviceCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        DeviceCommand::List => {
            let val = ctx.client.list_cloud_devices().await?;
            let rows: Vec<Vec<String>> = val
                .get("devices")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|d| {
                    let here = if d.get("this_device").and_then(Value::as_bool) == Some(true) {
                        "*"
                    } else {
                        ""
                    };
                    vec![
                        format!(
                            "{}{}",
                            d.get("id").and_then(Value::as_str).unwrap_or("-"),
                            here
                        ),
                        d.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        d.get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        d.get("platform")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        if d.get("online").and_then(Value::as_bool) == Some(true) {
                            "online"
                        } else {
                            "offline"
                        }
                        .to_string(),
                    ]
                })
                .collect();
            let human = render_table(
                &["ID", "NAME", "KIND", "PLATFORM", "STATUS"],
                &rows,
                ctx.is_tty,
            );
            Ok(CommandOutput::new(val).with_human(human))
        }
        DeviceCommand::SetKind { device, kind } => {
            let id = resolve_device_id(&ctx.client, &device)
                .await?
                .ok_or_else(|| ExecError::Usage("pass an explicit device UUID or name".into()))?;
            let val = ctx.client.set_cloud_device_kind(&id, &kind).await?;
            Ok(CommandOutput::new(val).with_human(format!("set device {id} kind -> {kind}")))
        }
        DeviceCommand::Remove { device } => {
            let id = resolve_device_id(&ctx.client, &device)
                .await?
                .ok_or_else(|| ExecError::Usage("pass an explicit device UUID or name".into()))?;
            let val = ctx.client.remove_cloud_device(&id).await?;
            Ok(
                CommandOutput::new(json!({ "removed": id, "response": val }))
                    .with_human(format!("removed device {id}")),
            )
        }
    }
}

// ---- Cloud account / trust / enrollments / teams ----

#[derive(Subcommand, Debug, Clone)]
pub enum CloudCommand {
    /// Inspect OpenRemote Cloud account & mesh status.
    Status,
    /// Begin OpenRemote Cloud sign-in (optionally opening the default browser).
    Signin {
        #[arg(long)]
        open: bool,
    },
    /// Cancel an in-progress Cloud sign-in.
    SigninCancel,
    /// Sign this computer out of OpenRemote Cloud.
    Signout,
    /// Read the local Cloud device trust policy (`/cloud/trust`).
    TrustGet,
    /// Update the local Cloud device trust policy from JSON.
    TrustSet {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Mint a one-time Linux machine enrollment install command.
    Enroll,
    /// Call OpenRemote Cloud Teams routes (`/cloud/teams/...`).
    Teams {
        #[arg(default_value = "GET")]
        method: String,
        #[arg(default_value = "")]
        subpath: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
}

impl CloudCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::Status | Self::TrustGet => AccessKind::Read,
            Self::Teams { method, .. } if method.eq_ignore_ascii_case("GET") => AccessKind::Read,
            _ => AccessKind::Control,
        };
        CommandMeta::new(Domain::Cloud, access)
    }
}

pub async fn run_cloud(cmd: CloudCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        CloudCommand::Status => {
            let val = ctx.client.cloud_status().await?;
            Ok(CommandOutput::new(val))
        }
        CloudCommand::Signin { open } => {
            let val = ctx.client.cloud_signin(open).await?;
            let url = val
                .get("authorize_url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(CommandOutput::new(val).with_human(format!("Open in browser: {url}")))
        }
        CloudCommand::SigninCancel => {
            let val = ctx.client.cloud_signin_cancel().await?;
            Ok(CommandOutput::new(val).with_human("cancelled sign-in"))
        }
        CloudCommand::Signout => {
            let val = ctx.client.cloud_signout().await?;
            Ok(CommandOutput::new(val).with_human("signed out of OpenRemote Cloud"))
        }
        CloudCommand::TrustGet => {
            let val = ctx.client.cloud_trust_get().await?;
            Ok(CommandOutput::new(val))
        }
        CloudCommand::TrustSet { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            let val = ctx.client.cloud_trust_set(body).await?;
            Ok(CommandOutput::new(val).with_human("updated cloud trust policy"))
        }
        CloudCommand::Enroll => {
            let val = ctx.client.cloud_create_enrollment().await?;
            let cmd_str = val
                .get("install_command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(CommandOutput::new(val).with_human(cmd_str))
        }
        CloudCommand::Teams {
            method,
            subpath,
            json_body,
            file,
        } => {
            let m: Method = method
                .to_ascii_uppercase()
                .parse()
                .map_err(|_| ExecError::Usage(format!("invalid HTTP method '{method}'")))?;
            let body =
                load_json_input(json_body.as_deref(), file.as_deref()).map_err(ExecError::Usage)?;
            let val = ctx.client.cloud_teams_request(m, &subpath, body).await?;
            Ok(CommandOutput::new(val))
        }
    }
}

// ---- Local / SSH machines ----

#[derive(Subcommand, Debug, Clone)]
pub enum MachineCommand {
    /// List configured local/SSH machines.
    List,
    /// Show status for one machine, or summary of local daemon + machines.
    Status { machine_id: Option<String> },
    /// Add a machine from JSON specification.
    Add {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Remove a configured machine.
    Remove { machine_id: String },
    /// Install an App/harness onto a machine.
    InstallHarness {
        machine_id: String,
        harness: String,
        #[arg(long)]
        with_runtime: bool,
    },
}

impl MachineCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List | Self::Status { .. } => AccessKind::Read,
            Self::Add { .. } | Self::Remove { .. } | Self::InstallHarness { .. } => {
                AccessKind::Control
            }
        };
        CommandMeta::new(Domain::Machines, access)
    }
}

pub async fn run_machine(
    cmd: MachineCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        MachineCommand::List => {
            let val = ctx.client.list_machines().await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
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
                        row.get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "NAME", "STATUS"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        MachineCommand::Status { machine_id } => {
            let val = match machine_id {
                Some(sel) => {
                    let id = resolve_machine_id(&ctx.client, &sel).await?;
                    ctx.client.get_machine(&id).await?
                }
                None => {
                    let caps = ctx.client.capabilities().await?;
                    let machines = ctx.client.list_machines().await?;
                    json!({
                        "daemon": caps.get("daemon").cloned().unwrap_or(Value::Null),
                        "apps": caps.get("harnesses").cloned().unwrap_or(Value::Null),
                        "machines": machines,
                    })
                }
            };
            let human = if let Some(version) = val.get("daemon").and_then(Value::as_str) {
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
                format!("daemon {version} - {apps} App(s), {machines} machine(s)")
            } else {
                let id = val.get("id").and_then(Value::as_str).unwrap_or("-");
                let status = val.get("status").and_then(Value::as_str).unwrap_or("-");
                format!("{id}\t{status}")
            };
            Ok(CommandOutput::new(val).with_human(human))
        }
        MachineCommand::Add { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            let val = ctx
                .client
                .create_machine(body, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val))
        }
        MachineCommand::Remove { machine_id } => {
            let id = resolve_machine_id(&ctx.client, &machine_id).await?;
            let val = ctx
                .client
                .remove_machine(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("removed machine {id}")))
        }
        MachineCommand::InstallHarness {
            machine_id,
            harness,
            with_runtime,
        } => {
            let id = resolve_machine_id(&ctx.client, &machine_id).await?;
            let val = ctx
                .client
                .install_harness(&id, &harness, with_runtime, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("installed harness {harness} on {id}")))
        }
    }
}

// ---- Apps / Harnesses & Managed Accounts ----

#[derive(Subcommand, Debug, Clone)]
pub enum AppCommand {
    /// List available agent harnesses (alias for `capabilities`).
    List,
    /// List advertised models for one harness.
    Models { app: String },
    /// Re-probe / refresh a harness's model catalog.
    Refresh { app: String },
    /// Start interactive sign-in for a harness.
    SigninStart { app: String },
    /// Inspect harness sign-in status.
    SigninStatus { app: String },
    /// Send input to a harness sign-in session.
    SigninInput { app: String, text: String },
    /// Stop an active harness sign-in session.
    SigninStop { app: String },
    /// List managed accounts for a harness.
    AccountsList { app: String },
    /// Create a managed account for a harness from JSON.
    AccountsCreate {
        app: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Update a managed account for a harness from JSON.
    AccountsUpdate {
        app: String,
        account_id: String,
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
}

impl AppCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List
            | Self::Models { .. }
            | Self::SigninStatus { .. }
            | Self::AccountsList { .. } => AccessKind::Read,
            _ => AccessKind::Control,
        };
        CommandMeta::new(Domain::Apps, access)
    }
}

pub async fn run_app(cmd: AppCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        AppCommand::List => super::daemon::run_capabilities(ctx).await,
        AppCommand::Models { app } => {
            let val = ctx.client.harness_models(&app).await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| {
                    vec![
                        m.get("model")
                            .or_else(|| m.get("id"))
                            .or_else(|| m.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        m.get("label")
                            .or_else(|| m.get("display_name"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["MODEL", "LABEL"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        AppCommand::Refresh { app } => {
            let val = ctx.client.refresh_harness_catalog(&app).await?;
            Ok(CommandOutput::new(val).with_human(format!("refreshed catalog for {app}")))
        }
        AppCommand::SigninStart { app } => Ok(CommandOutput::new(
            ctx.client.harness_signin_start(&app).await?,
        )),
        AppCommand::SigninStatus { app } => Ok(CommandOutput::new(
            ctx.client.harness_signin_status(&app).await?,
        )),
        AppCommand::SigninInput { app, text } => Ok(CommandOutput::new(
            ctx.client.harness_signin_input(&app, &text).await?,
        )),
        AppCommand::SigninStop { app } => Ok(CommandOutput::new(
            ctx.client.harness_signin_stop(&app).await?,
        )),
        AppCommand::AccountsList { app } => Ok(CommandOutput::new(
            ctx.client.list_app_accounts(&app).await?,
        )),
        AppCommand::AccountsCreate {
            app,
            json_body,
            file,
        } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client.create_app_account(&app, body).await?,
            ))
        }
        AppCommand::AccountsUpdate {
            app,
            account_id,
            json_body,
            file,
        } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client
                    .update_app_account(&app, &account_id, body)
                    .await?,
            ))
        }
    }
}

// ---- ACP Harnesses ----

#[derive(Subcommand, Debug, Clone)]
pub enum AcpCommand {
    /// List declarative ACP harnesses (`/acp/harnesses`).
    List,
    /// Save declarative ACP harnesses from a JSON array or `{"harnesses": [...]}`.
    Save {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
}

impl AcpCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List => AccessKind::Read,
            Self::Save { .. } => AccessKind::Write,
        };
        CommandMeta::new(Domain::Acp, access)
    }
}

pub async fn run_acp(cmd: AcpCommand, ctx: &ExecContext) -> Result<CommandOutput, ExecError> {
    match cmd {
        AcpCommand::List => Ok(CommandOutput::new(ctx.client.list_acp_harnesses().await?)),
        AcpCommand::Save { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            let val = ctx.client.save_acp_harnesses(body).await?;
            Ok(CommandOutput::new(val).with_human("saved ACP harnesses"))
        }
    }
}

// ---- Custom Model Endpoints ----

#[derive(Subcommand, Debug, Clone)]
pub enum EndpointCommand {
    /// List configured custom model endpoints.
    List {
        #[arg(long)]
        harness: Option<String>,
    },
    /// Create or update a custom model endpoint from JSON.
    Add {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Remove a custom model endpoint.
    Remove { id: String },
    /// Enable a custom model endpoint.
    Enable { id: String },
    /// Disable a custom model endpoint.
    Disable { id: String },
    /// Set the default custom model endpoint for a harness from JSON.
    SetDefault {
        #[arg(long)]
        json_body: Option<String>,
        #[arg(long)]
        file: Option<String>,
    },
    /// Fetch models advertised by a custom model endpoint.
    Models { id: String },
}

impl EndpointCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List { .. } | Self::Models { .. } => AccessKind::Read,
            _ => AccessKind::Write,
        };
        CommandMeta::new(Domain::Endpoints, access)
    }
}

pub async fn run_endpoint(
    cmd: EndpointCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        EndpointCommand::List { harness } => {
            let val = ctx.client.list_model_endpoints(harness.as_deref()).await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|e| {
                    vec![
                        e.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        e.get("harness")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        e.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        e.get("base_url")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                    ]
                })
                .collect();
            let human = render_table(&["ID", "HARNESS", "NAME", "BASE_URL"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        EndpointCommand::Add { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client
                    .save_model_endpoint(body, ctx.request_id.as_deref())
                    .await?,
            ))
        }
        EndpointCommand::Remove { id } => {
            let val = ctx
                .client
                .remove_model_endpoint(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("removed endpoint {id}")))
        }
        EndpointCommand::Enable { id } => {
            let val = ctx
                .client
                .set_model_endpoint_enabled(&id, true, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("enabled endpoint {id}")))
        }
        EndpointCommand::Disable { id } => {
            let val = ctx
                .client
                .set_model_endpoint_enabled(&id, false, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("disabled endpoint {id}")))
        }
        EndpointCommand::SetDefault { json_body, file } => {
            let body = load_json_input(json_body.as_deref(), file.as_deref())
                .map_err(ExecError::Usage)?
                .ok_or_else(|| ExecError::Usage("provide --json-body or --file".into()))?;
            Ok(CommandOutput::new(
                ctx.client
                    .set_default_model_endpoint(body, ctx.request_id.as_deref())
                    .await?,
            ))
        }
        EndpointCommand::Models { id } => Ok(CommandOutput::new(
            ctx.client.model_endpoint_models(&id).await?,
        )),
    }
}

// ---- Projects ----

#[derive(Subcommand, Debug, Clone)]
pub enum ProjectCommand {
    /// List registered project folders.
    List,
    /// Register one or more project folder paths.
    Add {
        #[arg(required = true)]
        folders: Vec<String>,
    },
    /// Remove a registered project by UUID, prefix, or folder path/basename.
    Remove { project: String },
}

impl ProjectCommand {
    pub fn meta(&self) -> CommandMeta {
        let access = match self {
            Self::List => AccessKind::Read,
            Self::Add { .. } | Self::Remove { .. } => AccessKind::Write,
        };
        CommandMeta::new(Domain::Projects, access)
    }
}

pub async fn run_project(
    cmd: ProjectCommand,
    ctx: &ExecContext,
) -> Result<CommandOutput, ExecError> {
    match cmd {
        ProjectCommand::List => {
            let val = ctx.client.list_projects().await?;
            let rows: Vec<Vec<String>> = val
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    let folders = p
                        .get("folders")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_else(|| "-".into());
                    vec![
                        p.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        folders,
                    ]
                })
                .collect();
            let human = render_table(&["ID", "FOLDERS"], &rows, ctx.is_tty);
            Ok(CommandOutput::new(val).with_human(human))
        }
        ProjectCommand::Add { folders } => {
            let val = ctx
                .client
                .save_project(folders, ctx.request_id.as_deref())
                .await?;
            let id = val
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(CommandOutput::new(val)
                .with_human(format!("registered project {id}"))
                .with_quiet(id))
        }
        ProjectCommand::Remove { project } => {
            let id = resolve_project_id(&ctx.client, &project).await?;
            let val = ctx
                .client
                .remove_project(&id, ctx.request_id.as_deref())
                .await?;
            Ok(CommandOutput::new(val).with_human(format!("removed project {id}")))
        }
    }
}
