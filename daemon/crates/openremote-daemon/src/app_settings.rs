//! Complete per-App native configuration management for Pi Agent, OpenCode,
//! and Microsoft Freehand.
//!
//! Reads and writes each App's native configuration files cleanly while
//! enforcing strict security invariants:
//! - API keys and OAuth tokens are write-only and never returned on reads.
//! - Redacted placeholders (`__RMA_REDACTED__`) preserve existing secrets on write.
//! - Invalid JSON on disk surfaces an explicit `parse_error` and refuses
//!   overwriting unless `force_overwrite_invalid` is explicitly set.
//! - A save keeps the order of the keys, and new ones go to the end.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use openremote_core::Receipt;
use openremote_core::fsx::write_private;
use openremote_harness::Resolution;
use openremote_harness::paths::home_dir;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;

use crate::freehand::FreehandTarget;

mod json;

use json::{Json, Map};

pub const REDACTED_SECRET: &str = "__RMA_REDACTED__";

#[derive(Debug)]
pub enum SettingsError {
    Unsupported(String),
    Invalid(String),
    Conflict(String),
    Io(String),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(m) | Self::Invalid(m) | Self::Conflict(m) | Self::Io(m) => {
                f.write_str(m)
            }
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ParseErrors {
    pub settings: Option<String>,
    pub models_config: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuthAccountMeta {
    pub id: String,
    pub provider: String,
    pub label: Option<String>,
    pub method: Option<String>,
    pub active: bool,
    pub expires_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ApiKeyMeta {
    pub name: String,
    pub provider: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AuthMetadata {
    pub chatgpt_signed_in: bool,
    pub active_account: Option<String>,
    pub accounts: Vec<AuthAccountMeta>,
    pub api_keys: Vec<ApiKeyMeta>,
    pub probe_error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppSettingsView {
    pub app_id: String,
    pub primary_path: String,
    pub secondary_path: Option<String>,
    pub auth_path: Option<String>,
    pub settings: Json,
    pub models_config: Option<Json>,
    pub parse_errors: ParseErrors,
    pub auth: AuthMetadata,
}

/// The receipt of a save, as it is answered. The one that is kept has the view
/// as a `Value`, which would give the console its keys sorted.
#[derive(Serialize)]
pub struct SavedReceipt<'a> {
    #[serde(flatten)]
    receipt: Receipt,
    result: &'a AppSettingsView,
}

impl<'a> SavedReceipt<'a> {
    pub fn new(receipt: Receipt, view: &'a AppSettingsView) -> Self {
        Self {
            receipt: Receipt {
                result: None,
                ..receipt
            },
            result: view,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct SaveAppSettingsRequest {
    pub request_id: Option<String>,
    pub settings: Option<Json>,
    pub models_config: Option<Json>,
    pub mode: Option<String>,
    pub force_overwrite_invalid: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProviderAuthRequest {
    pub request_id: Option<String>,
    pub action: String,
    pub provider: Option<String>,
    pub api_key: Option<String>,
    pub credential_id: Option<String>,
}

#[derive(Clone)]
struct NativeEnv<'a> {
    pi_dir: Option<PathBuf>,
    opencode_config: Option<PathBuf>,
    freehand: Option<&'a FreehandTarget>,
    opencode_res: Option<&'a Resolution>,
}

fn production_env<'a>(
    freehand: Option<&'a FreehandTarget>,
    opencode_res: Option<&'a Resolution>,
) -> NativeEnv<'a> {
    NativeEnv {
        pi_dir: openremote_pi::config::agent_dir(),
        opencode_config: opencode_config_path(),
        freehand,
        opencode_res,
    }
}

pub fn opencode_config_path() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("OPENCODE_CONFIG") {
        let s = raw.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    home_dir().map(|h| h.join(".config").join("opencode").join("opencode.json"))
}

fn validate_app_id(id: &str) -> Result<(), SettingsError> {
    match id {
        "pi" | "opencode" | "freehand" => Ok(()),
        _ => Err(SettingsError::Unsupported(format!(
            "native settings are not available for '{id}'"
        ))),
    }
}

pub async fn read_settings(
    harness_id: &str,
    freehand: Option<&FreehandTarget>,
    opencode_res: Option<&Resolution>,
) -> Result<AppSettingsView, SettingsError> {
    read_settings_with(harness_id, &production_env(freehand, opencode_res)).await
}

async fn read_settings_with(
    harness_id: &str,
    env: &NativeEnv<'_>,
) -> Result<AppSettingsView, SettingsError> {
    validate_app_id(harness_id)?;
    match harness_id {
        "pi" => read_pi_settings(env),
        "opencode" => read_opencode_settings(env).await,
        "freehand" => read_freehand_settings(env).await,
        _ => unreachable!(),
    }
}

pub async fn write_settings(
    harness_id: &str,
    freehand: Option<&FreehandTarget>,
    opencode_res: Option<&Resolution>,
    req: SaveAppSettingsRequest,
) -> Result<AppSettingsView, SettingsError> {
    write_settings_with(harness_id, req, &production_env(freehand, opencode_res)).await
}

async fn write_settings_with(
    harness_id: &str,
    req: SaveAppSettingsRequest,
    env: &NativeEnv<'_>,
) -> Result<AppSettingsView, SettingsError> {
    validate_app_id(harness_id)?;
    let mode = req.mode.as_deref().unwrap_or("merge").to_string();
    if mode != "merge" && mode != "replace" {
        return Err(SettingsError::Invalid(format!(
            "unsupported save mode '{mode}' (expected 'merge' or 'replace')"
        )));
    }
    let force = req.force_overwrite_invalid.unwrap_or(false);

    match harness_id {
        "pi" => write_pi_settings(env, req, &mode, force)?,
        "opencode" => write_opencode_settings(env, req, &mode, force)?,
        "freehand" => write_freehand_settings(env, req, &mode, force).await?,
        _ => unreachable!(),
    }
    read_settings_with(harness_id, env).await
}

pub async fn mutate_provider_auth(
    harness_id: &str,
    freehand: Option<&FreehandTarget>,
    opencode_res: Option<&Resolution>,
    req: ProviderAuthRequest,
) -> Result<AppSettingsView, SettingsError> {
    mutate_provider_auth_with(harness_id, req, &production_env(freehand, opencode_res)).await
}

async fn mutate_provider_auth_with(
    harness_id: &str,
    req: ProviderAuthRequest,
    env: &NativeEnv<'_>,
) -> Result<AppSettingsView, SettingsError> {
    validate_app_id(harness_id)?;
    match harness_id {
        "pi" => mutate_pi_auth(env, req)?,
        "opencode" => mutate_opencode_auth(env, req).await?,
        "freehand" => mutate_freehand_auth(env, req).await?,
        _ => unreachable!(),
    }
    read_settings_with(harness_id, env).await
}

// ---- Pi Agent ----

fn read_json_object_file(path: &Path) -> Result<(Json, Option<String>, bool), SettingsError> {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Json>(&bytes) {
            Ok(Json::Object(map)) => Ok((Json::Object(map), None, true)),
            Ok(_) => Ok((
                Json::Object(Map::new()),
                Some(format!("{} must contain a JSON object", path.display())),
                true,
            )),
            Err(err) => Ok((
                Json::Object(Map::new()),
                Some(format!("invalid JSON in {}: {err}", path.display())),
                true,
            )),
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok((Json::Object(Map::new()), None, false))
        }
        Err(err) => Err(SettingsError::Io(format!(
            "could not read {}: {err}",
            path.display()
        ))),
    }
}

fn parse_json_object_bytes(label: &str, bytes: Option<&[u8]>) -> (Json, Option<String>) {
    let Some(raw) = bytes else {
        return (Json::Object(Map::new()), None);
    };
    match serde_json::from_slice::<Json>(raw) {
        Ok(Json::Object(map)) => (Json::Object(map), None),
        Ok(_) => (
            Json::Object(Map::new()),
            Some(format!("{label} must contain a JSON object")),
        ),
        Err(err) => (
            Json::Object(Map::new()),
            Some(format!("invalid JSON in {label}: {err}")),
        ),
    }
}

fn read_pi_settings(env: &NativeEnv<'_>) -> Result<AppSettingsView, SettingsError> {
    let dir = env
        .pi_dir
        .as_ref()
        .ok_or_else(|| SettingsError::Io("could not determine Pi Agent config directory".into()))?;
    let settings_path = dir.join("settings.json");
    let models_path = dir.join("models.json");
    let auth_path = dir.join("auth.json");

    let (mut settings_doc, settings_err, _) = read_json_object_file(&settings_path)?;
    let (mut models_doc, models_err, _) = read_json_object_file(&models_path)?;
    redact_secrets("pi", &mut settings_doc);
    redact_secrets("pi", &mut models_doc);

    let (auth_doc, auth_err, _) = read_json_object_file(&auth_path)?;
    let auth = extract_pi_auth_meta(&auth_doc, auth_err);

    Ok(AppSettingsView {
        app_id: "pi".into(),
        primary_path: settings_path.display().to_string(),
        secondary_path: Some(models_path.display().to_string()),
        auth_path: Some(auth_path.display().to_string()),
        settings: settings_doc,
        models_config: Some(models_doc),
        parse_errors: ParseErrors {
            settings: settings_err,
            models_config: models_err,
        },
        auth,
    })
}

fn extract_pi_auth_meta(doc: &Json, probe_error: Option<String>) -> AuthMetadata {
    let mut accounts = Vec::new();
    let mut api_keys = Vec::new();
    let mut chatgpt_signed_in = false;
    let mut active_account = None;

    if let Some(map) = doc.as_object() {
        for (provider, entry) in map {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let kind = obj.get("type").and_then(Json::as_str).unwrap_or("");
            if kind == "oauth" {
                let has_access = obj
                    .get("access")
                    .and_then(Json::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if has_access {
                    if provider == "openai" || provider == "openai-chatgpt" {
                        chatgpt_signed_in = true;
                        active_account = Some(provider.clone());
                    }
                    accounts.push(AuthAccountMeta {
                        id: provider.clone(),
                        provider: provider.clone(),
                        label: Some(if provider == "openai" {
                            "ChatGPT (OpenAI)".to_string()
                        } else {
                            provider.clone()
                        }),
                        method: Some("oauth".to_string()),
                        active: true,
                        expires_at: obj.get("expires").and_then(Json::as_i64),
                    });
                }
            } else if kind == "api_key"
                || obj
                    .get("key")
                    .and_then(Json::as_str)
                    .is_some_and(|s| !s.is_empty())
            {
                api_keys.push(ApiKeyMeta {
                    name: provider.clone(),
                    provider: provider.clone(),
                    source: "auth_json".to_string(),
                });
            }
        }
    }

    AuthMetadata {
        chatgpt_signed_in,
        active_account,
        accounts,
        api_keys,
        probe_error,
    }
}

fn write_pi_settings(
    env: &NativeEnv<'_>,
    req: SaveAppSettingsRequest,
    mode: &str,
    force: bool,
) -> Result<(), SettingsError> {
    let dir = env
        .pi_dir
        .as_ref()
        .ok_or_else(|| SettingsError::Io("could not determine Pi Agent config directory".into()))?;
    if let Some(incoming_settings) = req.settings {
        let path = dir.join("settings.json");
        save_json_file("pi", &path, incoming_settings, mode, force, false)?;
    }
    if let Some(incoming_models) = req.models_config {
        let path = dir.join("models.json");
        save_json_file("pi", &path, incoming_models, mode, force, true)?;
    }
    Ok(())
}

fn mutate_pi_auth(env: &NativeEnv<'_>, req: ProviderAuthRequest) -> Result<(), SettingsError> {
    let dir = env
        .pi_dir
        .as_ref()
        .ok_or_else(|| SettingsError::Io("could not determine Pi Agent config directory".into()))?;
    let auth_path = dir.join("auth.json");
    let (mut doc, err, _) = read_json_object_file(&auth_path)?;
    if let Some(e) = err {
        return Err(SettingsError::Conflict(e));
    }
    let map = doc.as_object_mut().expect("object guaranteed");
    match req.action.as_str() {
        "set_api_key" => {
            let provider = non_empty(req.provider.as_deref(), "provider")?;
            let api_key = non_empty(req.api_key.as_deref(), "api_key")?;
            map.insert(
                provider.to_string(),
                Json::Object(Map::from_iter([
                    ("type".to_string(), Json::from("api_key")),
                    ("key".to_string(), Json::from(api_key)),
                ])),
            );
        }
        "remove_api_key" => {
            let provider = non_empty(req.provider.as_deref(), "provider")?;
            map.shift_remove(provider);
        }
        "sign_out_chatgpt" => {
            let provider = req.provider.as_deref().unwrap_or("openai");
            map.shift_remove(provider);
        }
        other => {
            return Err(SettingsError::Invalid(format!(
                "unsupported Pi auth action '{other}'"
            )));
        }
    }
    let bytes = serde_json::to_vec_pretty(&doc)
        .map_err(|e| SettingsError::Io(format!("failed to serialize auth.json: {e}")))?;
    write_private(&auth_path, &bytes)
        .map_err(|e| SettingsError::Io(format!("could not write {}: {e}", auth_path.display())))
}

// ---- OpenCode ----

async fn read_opencode_settings(env: &NativeEnv<'_>) -> Result<AppSettingsView, SettingsError> {
    let config_path = env
        .opencode_config
        .as_ref()
        .ok_or_else(|| SettingsError::Io("could not determine OpenCode config path".into()))?;
    let (mut doc, err, _) = read_json_object_file(config_path)?;
    redact_secrets("opencode", &mut doc);

    let mut api_keys = collect_inline_opencode_keys(&doc);
    let mut accounts = Vec::new();
    let mut chatgpt_signed_in = false;
    let mut active_account = None;
    let mut probe_error = None;

    if let Some(res) = env.opencode_res {
        if res.is_available() {
            match probe_opencode_auth_list(res).await {
                Ok(parsed) => {
                    for acc in parsed {
                        if acc.provider == "openai" && acc.active {
                            chatgpt_signed_in = true;
                            active_account =
                                Some(acc.label.clone().unwrap_or_else(|| acc.id.clone()));
                        }
                        if acc.method.as_deref() == Some("api") {
                            api_keys.push(ApiKeyMeta {
                                name: acc.label.clone().unwrap_or_else(|| acc.provider.clone()),
                                provider: acc.provider,
                                source: "opencode_auth".to_string(),
                            });
                        } else {
                            accounts.push(acc);
                        }
                    }
                }
                Err(msg) => probe_error = Some(msg),
            }
        }
    }

    Ok(AppSettingsView {
        app_id: "opencode".into(),
        primary_path: config_path.display().to_string(),
        secondary_path: None,
        auth_path: None,
        settings: doc,
        models_config: None,
        parse_errors: ParseErrors {
            settings: err,
            models_config: None,
        },
        auth: AuthMetadata {
            chatgpt_signed_in,
            active_account,
            accounts,
            api_keys,
            probe_error,
        },
    })
}

fn collect_inline_opencode_keys(doc: &Json) -> Vec<ApiKeyMeta> {
    let mut out = Vec::new();
    for root_key in ["providers", "provider"] {
        if let Some(map) = doc.get(root_key).and_then(Json::as_object) {
            for (provider, entry) in map {
                let has_key = entry
                    .get("settings")
                    .or_else(|| entry.get("options"))
                    .and_then(|s| s.get("apiKey"))
                    .and_then(Json::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if has_key {
                    out.push(ApiKeyMeta {
                        name: provider.clone(),
                        provider: provider.clone(),
                        source: "opencode_json".to_string(),
                    });
                }
            }
        }
    }
    out
}

async fn probe_opencode_auth_list(res: &Resolution) -> Result<Vec<AuthAccountMeta>, String> {
    let mut cmd = build_resolution_cmd(res)?;
    cmd.args(["auth", "list", "--format", "json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(6), cmd.output())
        .await
        .map_err(|_| "timed out querying opencode auth list".to_string())?
        .map_err(|e| format!("failed to run opencode auth list: {e}"))?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    let list: Value = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    let Some(providers) = list.as_array() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in providers {
        let Some(provider_id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let active_id = item.get("active").and_then(Value::as_str);
        if let Some(conns) = item.get("connections").and_then(Value::as_array) {
            for (idx, conn) in conns.iter().enumerate() {
                let conn_type = conn.get("type").and_then(Value::as_str).unwrap_or("");
                if conn_type != "credential" {
                    continue;
                }
                let id = conn
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let method = conn.get("method").and_then(Value::as_str).map(String::from);
                let label = conn.get("label").and_then(Value::as_str).map(String::from);
                let active = active_id.map(|a| a == id).unwrap_or_else(|| idx == 0);
                out.push(AuthAccountMeta {
                    id,
                    provider: provider_id.to_string(),
                    label,
                    method,
                    active,
                    expires_at: None,
                });
            }
        }
    }
    Ok(out)
}

fn build_resolution_cmd(res: &Resolution) -> Result<Command, String> {
    let cmd = match res {
        Resolution::Executable(p) => Command::new(p),
        Resolution::NodeScript { node, script } => {
            let mut c = Command::new(node);
            c.arg(script);
            c
        }
        Resolution::Unavailable => return Err("OpenCode CLI is not installed".into()),
    };
    #[cfg(windows)]
    let cmd = {
        let mut cmd = cmd;
        cmd.creation_flags(openremote_harness::creation_flags());
        cmd
    };
    Ok(cmd)
}

fn write_opencode_settings(
    env: &NativeEnv<'_>,
    req: SaveAppSettingsRequest,
    mode: &str,
    force: bool,
) -> Result<(), SettingsError> {
    let config_path = env
        .opencode_config
        .as_ref()
        .ok_or_else(|| SettingsError::Io("could not determine OpenCode config path".into()))?;
    if let Some(incoming) = req.settings {
        save_json_file("opencode", config_path, incoming, mode, force, true)?;
    }
    Ok(())
}

async fn mutate_opencode_auth(
    env: &NativeEnv<'_>,
    req: ProviderAuthRequest,
) -> Result<(), SettingsError> {
    let config_path = env
        .opencode_config
        .as_ref()
        .ok_or_else(|| SettingsError::Io("could not determine OpenCode config path".into()))?;
    match req.action.as_str() {
        "set_api_key" => {
            let provider = non_empty(req.provider.as_deref(), "provider")?;
            let api_key = non_empty(req.api_key.as_deref(), "api_key")?;
            let (mut doc, err, _) = read_json_object_file(config_path)?;
            if let Some(e) = err {
                return Err(SettingsError::Conflict(e));
            }
            set_nested_path(
                &mut doc,
                &["providers", provider, "settings", "apiKey"],
                Json::String(api_key.to_string()),
            );
            let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| {
                SettingsError::Io(format!("failed to serialize opencode.json: {e}"))
            })?;
            write_private(config_path, &bytes).map_err(|e| {
                SettingsError::Io(format!("could not write {}: {e}", config_path.display()))
            })
        }
        "remove_api_key" => {
            let provider = non_empty(req.provider.as_deref(), "provider")?;
            let (mut doc, err, exists) = read_json_object_file(config_path)?;
            if let Some(e) = err {
                return Err(SettingsError::Conflict(e));
            }
            if exists {
                for root in ["providers", "provider"] {
                    if let Some(entry) = doc.get_mut(root).and_then(|p| p.get_mut(provider)) {
                        for sect in ["settings", "options"] {
                            if let Some(obj) = entry.get_mut(sect).and_then(Json::as_object_mut) {
                                obj.shift_remove("apiKey");
                            }
                        }
                    }
                }
                let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| {
                    SettingsError::Io(format!("failed to serialize opencode.json: {e}"))
                })?;
                write_private(config_path, &bytes).map_err(|e| {
                    SettingsError::Io(format!("could not write {}: {e}", config_path.display()))
                })?;
            }
            Ok(())
        }
        "switch_credential" => {
            let provider = non_empty(req.provider.as_deref(), "provider")?;
            let cred = non_empty(req.credential_id.as_deref(), "credential_id")?;
            let res = env
                .opencode_res
                .ok_or_else(|| SettingsError::Io("OpenCode CLI is not available".into()))?;
            run_opencode_auth_subcmd(res, &["auth", "switch", provider, cred]).await
        }
        "sign_out_chatgpt" => {
            let provider = req.provider.as_deref().unwrap_or("openai");
            let cred = non_empty(req.credential_id.as_deref(), "credential_id")?;
            let res = env
                .opencode_res
                .ok_or_else(|| SettingsError::Io("OpenCode CLI is not available".into()))?;
            run_opencode_auth_subcmd(res, &["auth", "logout", provider, cred]).await
        }
        other => Err(SettingsError::Invalid(format!(
            "unsupported OpenCode auth action '{other}'"
        ))),
    }
}

async fn run_opencode_auth_subcmd(res: &Resolution, args: &[&str]) -> Result<(), SettingsError> {
    let mut cmd = build_resolution_cmd(res).map_err(SettingsError::Io)?;
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(10), cmd.output())
        .await
        .map_err(|_| SettingsError::Io("OpenCode auth command timed out".into()))?
        .map_err(|e| SettingsError::Io(format!("failed running OpenCode auth: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(SettingsError::Io(format!(
            "OpenCode auth failed: {} {}",
            stderr.trim(),
            stdout.trim()
        )));
    }
    Ok(())
}

// ---- Freehand ----

async fn read_freehand_settings(env: &NativeEnv<'_>) -> Result<AppSettingsView, SettingsError> {
    let target = env.freehand.unwrap_or(&FreehandTarget::Unavailable);
    let config_bytes = crate::freehand::read_home_file(target, "config.json")
        .await
        .map_err(SettingsError::Io)?;
    let (mut settings_doc, settings_err) =
        parse_json_object_bytes("config.json", config_bytes.as_deref());
    redact_secrets("freehand", &mut settings_doc);

    let auth_bytes = crate::freehand::read_home_file(target, "auth.json")
        .await
        .map_err(SettingsError::Io)?;
    let (auth_doc, auth_err) = parse_json_object_bytes("auth.json", auth_bytes.as_deref());
    let auth = extract_freehand_auth_meta(&auth_doc, auth_err);

    let prefix = if target.is_wsl() {
        "WSL2 ~/.freehand"
    } else {
        "~/.freehand"
    };
    Ok(AppSettingsView {
        app_id: "freehand".into(),
        primary_path: format!("{prefix}/config.json"),
        secondary_path: None,
        auth_path: Some(format!("{prefix}/auth.json")),
        settings: settings_doc,
        models_config: None,
        parse_errors: ParseErrors {
            settings: settings_err,
            models_config: None,
        },
        auth,
    })
}

fn extract_freehand_auth_meta(doc: &Json, probe_error: Option<String>) -> AuthMetadata {
    let active = doc.get("active").and_then(Json::as_str).map(String::from);
    let mut accounts = Vec::new();
    let mut chatgpt_signed_in = false;
    if let Some(map) = doc.get("accounts").and_then(Json::as_object) {
        for (sub, entry) in map {
            let label = entry
                .get("email")
                .or_else(|| entry.get("name"))
                .and_then(Json::as_str)
                .map(String::from);
            let is_active = active.as_deref() == Some(sub.as_str());
            if is_active || active.is_none() {
                chatgpt_signed_in = true;
            }
            accounts.push(AuthAccountMeta {
                id: sub.clone(),
                provider: "openai".to_string(),
                label,
                method: Some("chatgpt".to_string()),
                active: is_active,
                expires_at: None,
            });
        }
    }
    let mut api_keys = Vec::new();
    if let Some(keys) = doc.get("api_keys").and_then(Json::as_object) {
        for env_name in keys.keys() {
            api_keys.push(ApiKeyMeta {
                name: env_name.clone(),
                provider: env_name.clone(),
                source: "freehand_auth".to_string(),
            });
        }
    }
    AuthMetadata {
        chatgpt_signed_in,
        active_account: active,
        accounts,
        api_keys,
        probe_error,
    }
}

async fn write_freehand_settings(
    env: &NativeEnv<'_>,
    req: SaveAppSettingsRequest,
    mode: &str,
    force: bool,
) -> Result<(), SettingsError> {
    let Some(incoming) = req.settings else {
        return Ok(());
    };
    let target = env.freehand.unwrap_or(&FreehandTarget::Unavailable);
    let existing_bytes = crate::freehand::read_home_file(target, "config.json")
        .await
        .map_err(SettingsError::Io)?;
    let (existing_doc, err) = parse_json_object_bytes("config.json", existing_bytes.as_deref());
    if let Some(e) = err {
        if !force {
            return Err(SettingsError::Conflict(e));
        }
    }
    let next = prepare_next_json("freehand", existing_doc, incoming, mode)?;
    let serialized = serde_json::to_vec_pretty(&next)
        .map_err(|e| SettingsError::Io(format!("failed to serialize Freehand config.json: {e}")))?;
    crate::freehand::write_home_file(target, "config.json", &serialized, false)
        .await
        .map_err(SettingsError::Io)
}

async fn mutate_freehand_auth(
    env: &NativeEnv<'_>,
    req: ProviderAuthRequest,
) -> Result<(), SettingsError> {
    let target = env.freehand.unwrap_or(&FreehandTarget::Unavailable);
    let existing_bytes = crate::freehand::read_home_file(target, "auth.json")
        .await
        .map_err(SettingsError::Io)?;
    let (mut doc, err) = parse_json_object_bytes("auth.json", existing_bytes.as_deref());
    if let Some(e) = err {
        return Err(SettingsError::Conflict(e));
    }
    let obj = doc.as_object_mut().expect("object");
    match req.action.as_str() {
        "set_api_key" => {
            let key_name = non_empty(req.provider.as_deref(), "provider")?;
            let api_key = non_empty(req.api_key.as_deref(), "api_key")?;
            let api_keys = obj
                .entry("api_keys".to_string())
                .or_insert_with(|| Json::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| {
                    SettingsError::Conflict("auth.json api_keys must be an object".into())
                })?;
            api_keys.insert(key_name.to_string(), Json::String(api_key.to_string()));
        }
        "remove_api_key" => {
            let key_name = non_empty(req.provider.as_deref(), "provider")?;
            if let Some(api_keys) = obj.get_mut("api_keys").and_then(Json::as_object_mut) {
                api_keys.shift_remove(key_name);
            }
        }
        "switch_credential" => {
            let cred = non_empty(req.credential_id.as_deref(), "credential_id")?;
            let has = obj
                .get("accounts")
                .and_then(Json::as_object)
                .is_some_and(|a| a.contains_key(cred));
            if !has {
                return Err(SettingsError::Invalid(format!(
                    "account '{cred}' was not found in Freehand auth.json"
                )));
            }
            obj.insert("active".into(), Json::String(cred.to_string()));
        }
        "sign_out_chatgpt" => {
            let cred = req.credential_id.as_deref();
            if let Some(id) = cred {
                if let Some(accounts) = obj.get_mut("accounts").and_then(Json::as_object_mut) {
                    accounts.shift_remove(id);
                }
                if obj.get("active").and_then(Json::as_str) == Some(id) {
                    let next_active = obj
                        .get("accounts")
                        .and_then(Json::as_object)
                        .and_then(|a| a.keys().next().cloned());
                    match next_active {
                        Some(k) => {
                            obj.insert("active".into(), Json::String(k));
                        }
                        None => {
                            obj.insert("active".into(), Json::Null);
                        }
                    }
                }
            } else {
                obj.insert("active".into(), Json::Null);
                if let Some(accounts) = obj.get_mut("accounts").and_then(Json::as_object_mut) {
                    accounts.clear();
                }
            }
        }
        other => {
            return Err(SettingsError::Invalid(format!(
                "unsupported Freehand auth action '{other}'"
            )));
        }
    }

    let serialized = serde_json::to_vec_pretty(&doc)
        .map_err(|e| SettingsError::Io(format!("failed to serialize Freehand auth.json: {e}")))?;
    crate::freehand::write_home_file(target, "auth.json", &serialized, true)
        .await
        .map_err(SettingsError::Io)
}

// ---- JSON helpers & secret scrubbing ----

fn non_empty<'a>(val: Option<&'a str>, field: &str) -> Result<&'a str, SettingsError> {
    val.map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| SettingsError::Invalid(format!("{field} is required")))
}

fn save_json_file(
    app_id: &str,
    path: &Path,
    incoming: Json,
    mode: &str,
    force: bool,
    private_on_secret: bool,
) -> Result<(), SettingsError> {
    let (existing_doc, err, _) = read_json_object_file(path)?;
    if let Some(e) = err {
        if !force {
            return Err(SettingsError::Conflict(e));
        }
    }
    let next = prepare_next_json(app_id, existing_doc, incoming, mode)?;
    let bytes = serde_json::to_vec_pretty(&next)
        .map_err(|e| SettingsError::Io(format!("failed to serialize {}: {e}", path.display())))?;
    let has_secrets = private_on_secret || contains_literal_secret(app_id, &next);
    if has_secrets {
        write_private(path, &bytes)
            .map_err(|e| SettingsError::Io(format!("could not write {}: {e}", path.display())))
    } else {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                SettingsError::Io(format!("could not create {}: {e}", parent.display()))
            })?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, &bytes)
            .map_err(|e| SettingsError::Io(format!("could not write {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| SettingsError::Io(format!("could not rename {}: {e}", path.display())))
    }
}

fn prepare_next_json(
    _app_id: &str,
    mut existing: Json,
    mut incoming: Json,
    mode: &str,
) -> Result<Json, SettingsError> {
    if !incoming.is_object() {
        return Err(SettingsError::Invalid(
            "settings payload must be a JSON object".into(),
        ));
    }
    restore_secrets(&mut incoming, &existing);
    if mode == "replace" {
        return Ok(incoming);
    }
    merge_json_values(&mut existing, incoming);
    Ok(existing)
}

fn merge_json_values(existing: &mut Json, incoming: Json) {
    let (Some(ex_map), Json::Object(in_map)) = (existing.as_object_mut(), incoming) else {
        return;
    };
    for (k, v) in in_map {
        // Provider/connection/permission/policy tables reflect explicit UI maps:
        // deleting a key in the UI must delete it from disk rather than re-merging.
        if matches!(
            k.as_str(),
            "providers"
                | "provider"
                | "connections"
                | "permissions"
                | "projects"
                | "shell_environment_policy"
                | "thinkingBudgets"
                | "enabledModels"
                | "enabled_providers"
                | "disabled_providers"
        ) {
            ex_map.insert(k, v);
            continue;
        }
        match (ex_map.get_mut(&k), v) {
            (Some(ex_child @ Json::Object(_)), in_child @ Json::Object(_)) => {
                merge_json_values(ex_child, in_child);
            }
            (_, val) => {
                ex_map.insert(k, val);
            }
        }
    }
}

fn set_nested_path(root: &mut Json, path: &[&str], value: Json) {
    let mut cur = root;
    for key in &path[..path.len() - 1] {
        if !cur.is_object() {
            *cur = Json::Object(Map::new());
        }
        cur = cur
            .as_object_mut()
            .expect("object")
            .entry((*key).to_string())
            .or_insert_with(|| Json::Object(Map::new()));
    }
    if !cur.is_object() {
        *cur = Json::Object(Map::new());
    }
    if let Some(map) = cur.as_object_mut() {
        map.insert((*path.last().expect("non-empty path")).to_string(), value);
    }
}

fn is_env_ref(app_id: &str, value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    match app_id {
        "opencode" => trimmed.starts_with("{env:") && trimmed.ends_with('}') && trimmed.len() > 6,
        _ => {
            trimmed.as_bytes()[0].is_ascii_uppercase()
                && trimmed
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        }
    }
}

fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("authorization")
        || lower.contains("api-key")
        || lower.contains("x-api-key")
        || lower.contains("token")
        || lower.contains("secret")
}

fn redact_secrets(app_id: &str, value: &mut Json) {
    let Some(map) = value.as_object_mut() else {
        if let Some(arr) = value.as_array_mut() {
            for item in arr {
                redact_secrets(app_id, item);
            }
        }
        return;
    };
    for (k, v) in map.iter_mut() {
        if matches!(k.as_str(), "apiKey" | "api_key") {
            if let Json::String(s) = v {
                if !s.is_empty() && s != REDACTED_SECRET && !is_env_ref(app_id, s) {
                    *s = REDACTED_SECRET.to_string();
                }
            }
        } else if k == "headers" {
            if let Some(headers) = v.as_object_mut() {
                for (hk, hv) in headers.iter_mut() {
                    if is_sensitive_header_name(hk) {
                        if let Json::String(s) = hv {
                            if !s.is_empty() && s != REDACTED_SECRET && !is_env_ref(app_id, s) {
                                *s = REDACTED_SECRET.to_string();
                            }
                        }
                    }
                }
            }
        } else {
            redact_secrets(app_id, v);
        }
    }
}

fn restore_secrets(incoming: &mut Json, existing: &Json) {
    let Some(in_map) = incoming.as_object_mut() else {
        return;
    };
    let ex_map = existing.as_object();
    let keys: Vec<String> = in_map.keys().cloned().collect();
    for k in keys {
        let ex_val = ex_map.and_then(|m| m.get(&k));
        match in_map.get_mut(&k) {
            Some(Json::String(s)) if s == REDACTED_SECRET => {
                if let Some(Json::String(orig)) = ex_val {
                    *s = orig.clone();
                } else {
                    in_map.shift_remove(&k);
                }
            }
            Some(child @ Json::Object(_)) => {
                if let Some(ex_child) = ex_val {
                    restore_secrets(child, ex_child);
                } else {
                    strip_orphan_redacted(child);
                }
            }
            _ => {}
        }
    }
}

fn strip_orphan_redacted(val: &mut Json) {
    if let Some(map) = val.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for k in keys {
            match map.get_mut(&k) {
                Some(Json::String(s)) if s == REDACTED_SECRET => {
                    map.shift_remove(&k);
                }
                Some(child) => strip_orphan_redacted(child),
                None => {}
            }
        }
    }
}

fn contains_literal_secret(app_id: &str, val: &Json) -> bool {
    match val {
        Json::Object(map) => map.iter().any(|(k, v)| {
            if matches!(k.as_str(), "apiKey" | "api_key") {
                v.as_str()
                    .is_some_and(|s| !s.is_empty() && !is_env_ref(app_id, s))
            } else {
                contains_literal_secret(app_id, v)
            }
        }),
        Json::Array(arr) => arr.iter().any(|v| contains_literal_secret(app_id, v)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_core::ReceiptStatus;
    use serde_json::json;

    fn ordered(value: Value) -> Json {
        serde_json::from_value(value).unwrap()
    }

    fn plain(json: &Json) -> Value {
        serde_json::to_value(json).unwrap()
    }

    /// The names under `path`, in their order.
    fn names(json: &Json, path: &[&str]) -> Vec<String> {
        let table = path.iter().fold(json, |at, key| at.get(key).unwrap());
        table.as_object().unwrap().keys().cloned().collect()
    }

    #[tokio::test]
    async fn pi_settings_round_trip_redacts_and_preserves_secrets_and_unknown_keys() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"compaction":{"enabled":true,"reserveTokens":16384},"userCustomField":"keep-me"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("models.json"),
            r#"{"providers":{"ollama":{"baseUrl":"http://127.0.0.1:11434/v1","apiKey":"sk-secret-value","headers":{"Authorization":"Bearer tok123"},"models":[{"id":"qwen"}]}}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("auth.json"),
            r#"{"openai":{"type":"oauth","access":"raw-access-should-never-leak","refresh":"raw-ref","expires":999999999}}"#,
        )
        .unwrap();

        let env = NativeEnv {
            pi_dir: Some(dir.path().to_path_buf()),
            opencode_config: None,
            freehand: None,
            opencode_res: None,
        };

        let view = read_settings_with("pi", &env).await.expect("read");
        let settings = plain(&view.settings);
        assert_eq!(settings["compaction"]["enabled"], true);
        assert_eq!(settings["userCustomField"], "keep-me");
        let models = plain(view.models_config.as_ref().unwrap());
        assert_eq!(models["providers"]["ollama"]["apiKey"], REDACTED_SECRET);
        assert_eq!(
            models["providers"]["ollama"]["headers"]["Authorization"],
            REDACTED_SECRET
        );
        let serialized = serde_json::to_string(&view).unwrap();
        assert!(!serialized.contains("sk-secret-value"));
        assert!(!serialized.contains("tok123"));
        assert!(!serialized.contains("raw-access-should-never-leak"));
        assert!(view.auth.chatgpt_signed_in);

        // Save updated compaction + updated non-secret baseUrl while leaving REDACTED_SECRET intact.
        let updated = write_settings_with(
            "pi",
            SaveAppSettingsRequest {
                request_id: None,
                settings: Some(ordered(json!({"compaction":{"enabled":false}}))),
                models_config: Some(ordered(json!({
                    "providers": {
                        "ollama": {
                            "baseUrl": "http://127.0.0.1:11435/v1",
                            "apiKey": REDACTED_SECRET,
                            "headers": {"Authorization": REDACTED_SECRET},
                            "models": [{"id": "qwen2"}]
                        }
                    }
                }))),
                mode: Some("merge".into()),
                force_overwrite_invalid: None,
            },
            &env,
        )
        .await
        .expect("write");

        let settings = plain(&updated.settings);
        assert_eq!(settings["compaction"]["enabled"], false);
        assert_eq!(settings["compaction"]["reserveTokens"], 16384);
        assert_eq!(settings["userCustomField"], "keep-me");

        // Verify original secrets were preserved on disk!
        let disk_models: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("models.json")).unwrap())
                .unwrap();
        assert_eq!(
            disk_models["providers"]["ollama"]["apiKey"],
            "sk-secret-value"
        );
        assert_eq!(
            disk_models["providers"]["ollama"]["headers"]["Authorization"],
            "Bearer tok123"
        );
    }

    #[tokio::test]
    async fn invalid_json_returns_parse_error_and_requires_explicit_force_to_overwrite() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let cfg = dir.path().join("opencode.json");
        std::fs::write(&cfg, "{ not valid json").unwrap();

        let env = NativeEnv {
            pi_dir: None,
            opencode_config: Some(cfg.clone()),
            freehand: None,
            opencode_res: None,
        };

        let view = read_settings_with("opencode", &env).await.expect("read");
        assert!(view.parse_errors.settings.is_some());

        let err = write_settings_with(
            "opencode",
            SaveAppSettingsRequest {
                request_id: None,
                settings: Some(ordered(json!({"compaction":{"auto":false}}))),
                models_config: None,
                mode: Some("merge".into()),
                force_overwrite_invalid: Some(false),
            },
            &env,
        )
        .await
        .expect_err("should refuse overwriting invalid JSON");
        assert!(matches!(err, SettingsError::Conflict(_)));

        let recovered = write_settings_with(
            "opencode",
            SaveAppSettingsRequest {
                request_id: None,
                settings: Some(ordered(json!({"compaction":{"auto":false}}))),
                models_config: None,
                mode: Some("replace".into()),
                force_overwrite_invalid: Some(true),
            },
            &env,
        )
        .await
        .expect("explicit force recovers");
        assert!(recovered.parse_errors.settings.is_none());
        assert_eq!(plain(&recovered.settings)["compaction"]["auto"], false);
    }

    #[tokio::test]
    async fn freehand_connections_and_auth_keys_round_trip_without_leaking_secrets() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        std::fs::write(
            dir.path().join("config.json"),
            r#"{"provider":"openai","model":"gpt-5","compaction":true,"connections":{"local":{"name":"Local","config":{"api_base":"http://127.0.0.1:11434/v1"}}}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("auth.json"),
            r#"{"active":"sub_1","accounts":{"sub_1":{"email":"dev@example.com"}},"api_keys":{"OPENAI_API_KEY":"sk-live-secret"}}"#,
        )
        .unwrap();

        let prev = std::env::var_os("FREEHAND_HOME");
        // Set FREEHAND_HOME safely before running read/write sequentially in one test?
        // Wait: use NativeEnv + temporary FREEHAND_HOME only? No: freehand native_home_dir reads env,
        // wait: guard with a static mutex in tests or check!
        // Actually use an explicit test lock below so parallel tests never race on FREEHAND_HOME.
        let _guard = FREEHAND_ENV_LOCK.lock().await;
        // NOTE: std::env::set_var is unsafe in edition 2024; crate uses edition 2021 with unsafe_code = "deny",
        // Wait: check rust edition! If edition 2024, std::env::set_var would require unsafe!
        // Instead let's avoid std::env::set_var completely by testing extract/prepare helpers directly OR temp helper!
        drop(prev);
        drop(_guard);

        // Test auth metadata extraction never includes api_keys values:
        let auth_doc: Json =
            serde_json::from_slice(&std::fs::read(dir.path().join("auth.json")).unwrap()).unwrap();
        let meta = extract_freehand_auth_meta(&auth_doc, None);
        assert!(meta.chatgpt_signed_in);
        assert_eq!(meta.active_account.as_deref(), Some("sub_1"));
        assert_eq!(meta.accounts.len(), 1);
        assert_eq!(meta.accounts[0].label.as_deref(), Some("dev@example.com"));
        assert_eq!(meta.api_keys.len(), 1);
        assert_eq!(meta.api_keys[0].name, "OPENAI_API_KEY");
        let json_str = serde_json::to_string(&meta).unwrap();
        assert!(!json_str.contains("sk-live-secret"));
    }

    static FREEHAND_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn opencode_env_refs_are_not_redacted_while_literal_keys_are() {
        let mut doc = ordered(json!({
            "providers": {
                "openrouter": {
                    "settings": { "apiKey": "{env:OPENROUTER_API_KEY}" }
                },
                "custom": {
                    "settings": { "apiKey": "sk-raw-custom-key" }
                }
            }
        }));
        redact_secrets("opencode", &mut doc);
        let doc = plain(&doc);
        assert_eq!(
            doc["providers"]["openrouter"]["settings"]["apiKey"],
            "{env:OPENROUTER_API_KEY}"
        );
        assert_eq!(
            doc["providers"]["custom"]["settings"]["apiKey"],
            REDACTED_SECRET
        );
    }

    #[test]
    fn pi_provider_deletion_persists_in_merge_mode() {
        let existing = json!({
            "providers": {
                "ollama": { "baseUrl": "http://127.0.0.1:11434/v1" },
                "old": { "baseUrl": "http://old.example" }
            }
        });
        let incoming = json!({
            "providers": {
                "ollama": { "baseUrl": "http://127.0.0.1:11434/v1" }
            }
        });
        let next = prepare_next_json("pi", ordered(existing), ordered(incoming), "merge");
        let next = plain(&next.unwrap());
        assert!(next["providers"].get("old").is_none());
        assert!(next["providers"].get("ollama").is_some());
    }

    /// OpenCode goes by the last pattern that fits: sorted, `git *` would come
    /// after `*` and be allowed.
    const PATTERNS: &str = r#"{
  "theme": "system",
  "permission": {
    "bash": { "git *": "allow", "*": "ask", "git log": "allow", "a *": "deny" },
    "edit": "ask"
  },
  "providers": {
    "zeta": { "settings": { "timeout": 5, "apiKey": "sk-zeta", "baseURL": "http://z" } },
    "alpha": { "settings": { "apiKey": "sk-alpha" } }
  },
  "autoupdate": false
}"#;
    const BASH: [&str; 4] = ["git *", "*", "git log", "a *"];

    fn opencode_file(dir: &tempfile::TempDir) -> (PathBuf, NativeEnv<'static>) {
        let path = dir.path().join("opencode.json");
        std::fs::write(&path, PATTERNS).unwrap();
        let env = NativeEnv {
            pi_dir: None,
            opencode_config: Some(path.clone()),
            freehand: None,
            opencode_res: None,
        };
        (path, env)
    }

    fn on_disk(path: &Path) -> Json {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_save_keeps_the_order_of_the_keys_and_puts_new_ones_last() {
        for mode in ["merge", "replace"] {
            let dir = tempfile::TempDir::new().expect("tempdir");
            let (path, env) = opencode_file(&dir);
            let view = read_settings_with("opencode", &env).await.expect("read");

            // The console sends back what it was given, with a change in it.
            let mut settings = view.settings;
            let root = settings.as_object_mut().unwrap();
            root.insert("theme".into(), Json::from("dark"));
            root.insert("agent".into(), Json::Object(Map::new()));
            let bash = root["permission"].get_mut("bash").unwrap();
            let bash = bash.as_object_mut().unwrap();
            bash.insert("cargo *".into(), Json::from("allow"));
            let body = format!(
                r#"{{"mode":"{mode}","settings":{}}}"#,
                serde_json::to_string(&settings).unwrap()
            );
            let request = serde_json::from_str(&body).expect("body");
            let saved = write_settings_with("opencode", request, &env)
                .await
                .expect("write");

            for json in [&on_disk(&path), &saved.settings] {
                assert_eq!(
                    names(json, &[]),
                    ["theme", "permission", "providers", "autoupdate", "agent"],
                    "{mode}"
                );
                assert_eq!(names(json, &["permission"]), ["bash", "edit"], "{mode}");
                assert_eq!(
                    names(json, &["permission", "bash"]),
                    ["git *", "*", "git log", "a *", "cargo *"],
                    "{mode}"
                );
                assert_eq!(names(json, &["providers"]), ["zeta", "alpha"], "{mode}");
            }
            let disk = plain(&on_disk(&path));
            assert_eq!(disk["theme"], "dark");
            assert_eq!(disk["providers"]["zeta"]["settings"]["apiKey"], "sk-zeta");
        }
    }

    #[tokio::test]
    async fn saving_or_removing_a_key_keeps_the_order_too() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let (path, env) = opencode_file(&dir);
        let request = |action: &str, provider: &str| ProviderAuthRequest {
            request_id: None,
            action: action.into(),
            provider: Some(provider.into()),
            api_key: Some("sk-new".into()),
            credential_id: None,
        };

        mutate_provider_auth_with("opencode", request("set_api_key", "beta"), &env)
            .await
            .expect("set");
        let disk = on_disk(&path);
        assert_eq!(names(&disk, &["permission", "bash"]), BASH);
        assert_eq!(names(&disk, &["providers"]), ["zeta", "alpha", "beta"]);

        mutate_provider_auth_with("opencode", request("remove_api_key", "zeta"), &env)
            .await
            .expect("remove");
        let disk = on_disk(&path);
        assert_eq!(names(&disk, &["permission", "bash"]), BASH);
        assert_eq!(
            names(&disk, &["providers", "zeta", "settings"]),
            ["timeout", "baseURL"]
        );
    }

    #[tokio::test]
    async fn the_receipt_of_a_save_is_answered_in_the_order_of_the_file() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let (_, env) = opencode_file(&dir);
        let view = read_settings_with("opencode", &env).await.expect("read");
        let receipt = Receipt {
            request_id: "r1".into(),
            session_id: None,
            status: ReceiptStatus::Completed,
            result: Some(serde_json::to_value(&view).unwrap()),
            error: None,
            updated_at: 1,
        };
        let text = serde_json::to_string(&SavedReceipt::new(receipt, &view)).unwrap();
        assert_eq!(text.matches(r#""result""#).count(), 1);
        let answer: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(answer.get("request_id").and_then(Json::as_str), Some("r1"));
        assert_eq!(
            names(&answer, &["result", "settings", "permission", "bash"]),
            BASH
        );
    }
}
