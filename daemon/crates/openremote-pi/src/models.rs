//! Pi's model catalog via `pi --mode rpc --no-session` `get_available_models`.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use openremote_harness::paths::home_dir;
use openremote_harness::{
    AccountLaunch, DriverError, LineReader, ModelDescriptor, Resolution, kill_tree,
};
use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::Command;

const MODELS_TIMEOUT: Duration = Duration::from_secs(20);

const BASE_EFFORTS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh"];
const MAX_EFFORTS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Probe Pi for all currently usable models across authenticated and custom
/// providers without creating a session file.
pub async fn models(resolution: &Resolution) -> Result<Vec<ModelDescriptor>, DriverError> {
    models_on(resolution, None).await
}

/// The same list as an added account has it, when one is given.
pub async fn models_on(
    resolution: &Resolution,
    account: Option<&AccountLaunch>,
) -> Result<Vec<ModelDescriptor>, DriverError> {
    let (program, prefix): (PathBuf, Vec<std::ffi::OsString>) = match resolution {
        Resolution::Executable(path) => (path.clone(), Vec::new()),
        Resolution::NodeScript { node, script } => {
            (node.clone(), vec![script.as_os_str().to_os_string()])
        }
        Resolution::Unavailable => {
            return Err(DriverError::Spawn("pi CLI not found".to_string()));
        }
    };
    let mut command = Command::new(program);
    command
        .args(&prefix)
        .args(account.iter().flat_map(|account| &account.args))
        .args(["--mode", "rpc", "--no-session"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(account) = account {
        command.current_dir(&account.home);
        account.apply(&mut command);
    } else if let Some(home) = home_dir().filter(|home| home.is_absolute() && home.is_dir()) {
        command.current_dir(home);
    }
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let mut child = command
        .spawn()
        .map_err(|e| DriverError::Spawn(format!("pi models: {e}")))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| DriverError::Spawn("stdin not piped".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| DriverError::Spawn("stdout not piped".into()))?;
    let exchange = async {
        stdin
            .write_all(b"{\"id\":\"or-models\",\"type\":\"get_available_models\"}\n")
            .await?;
        stdin.flush().await?;
        let mut reader = LineReader::new(BufReader::new(stdout));
        while let Some(line) = reader.next_line().await? {
            let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if frame.get("id").and_then(Value::as_str) == Some("or-models") {
                return Ok::<_, std::io::Error>(Some(frame));
            }
        }
        Ok(None)
    };
    let answer = tokio::time::timeout(MODELS_TIMEOUT, exchange).await;
    kill_tree(&mut child).await;
    let frame = match answer {
        Ok(Ok(Some(frame))) => frame,
        Ok(Ok(None)) => {
            return Err(DriverError::Protocol(
                "pi closed before get_available_models".into(),
            ));
        }
        Ok(Err(e)) => return Err(e.into()),
        Err(_) => {
            return Err(DriverError::Protocol(
                "pi get_available_models timed out".into(),
            ));
        }
    };
    if frame.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(DriverError::Harness(format!(
            "pi rejected get_available_models: {}",
            frame.get("error").cloned().unwrap_or(Value::Null)
        )));
    }
    let default_model = match account {
        Some(account) => crate::config::default_model_in(&account.home),
        None => crate::config::default_model(),
    }
    .map(|(model, _)| model);
    Ok(parse_available_models(&frame, default_model.as_deref()))
}

pub(crate) fn parse_available_models(
    frame: &Value,
    default_model: Option<&str>,
) -> Vec<ModelDescriptor> {
    let Some(rows) = frame.pointer("/data/models").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let id = row
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let provider = row
                .get("provider")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let model = match provider {
                Some(p) if !id.contains('/') => format!("{p}/{id}"),
                _ => id.to_string(),
            };
            let display_name = row
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
            let reasoning_efforts =
                if let Some(levels) = row.get("thinkingLevels").and_then(Value::as_array) {
                    levels
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                } else if row.get("reasoning").and_then(Value::as_bool) == Some(true) {
                    let lower = id.to_ascii_lowercase();
                    let tiers = if lower.contains("opus")
                        || lower.contains("gpt-5.6")
                        || lower.contains("gpt-6")
                    {
                        MAX_EFFORTS
                    } else {
                        BASE_EFFORTS
                    };
                    tiers.iter().map(|s| (*s).to_string()).collect()
                } else {
                    Vec::new()
                };
            let is_default = default_model.is_some_and(|def| def == model || def == id);
            Some(ModelDescriptor {
                model,
                display_name,
                resolved_model: Some(id.to_string()),
                reasoning_efforts,
                is_default,
                detail: provider.map(String::from),
                note: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_available_models_with_efforts_and_default() {
        let frame = json!({
            "id": "or-models",
            "type": "response",
            "command": "get_available_models",
            "success": true,
            "data": {
                "models": [
                    {
                        "id": "gpt-6.1-sol",
                        "provider": "openai",
                        "name": "GPT-6.1 Sol",
                        "reasoning": true,
                        "contextWindow": 400000,
                        "maxTokens": 128000
                    },
                    {
                        "id": "qwen2.5-coder:7b",
                        "provider": "ollama",
                        "name": "Qwen 2.5 Coder 7B",
                        "reasoning": false
                    },
                    {
                        "id": "custom-think",
                        "provider": "openrouter",
                        "thinkingLevels": ["off", "low", "high"]
                    }
                ]
            }
        });
        let rows = parse_available_models(&frame, Some("openai/gpt-6.1-sol"));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].model, "openai/gpt-6.1-sol");
        assert_eq!(rows[0].display_name.as_deref(), Some("GPT-6.1 Sol"));
        assert_eq!(rows[0].resolved_model.as_deref(), Some("gpt-6.1-sol"));
        assert!(rows[0].is_default);
        assert!(rows[0].reasoning_efforts.contains(&"max".to_string()));
        assert_eq!(rows[0].detail.as_deref(), Some("openai"));

        assert_eq!(rows[1].model, "ollama/qwen2.5-coder:7b");
        assert!(!rows[1].is_default);
        assert!(rows[1].reasoning_efforts.is_empty());

        assert_eq!(rows[2].reasoning_efforts, vec!["off", "low", "high"]);

        let empty = parse_available_models(&json!({"data": {"models": []}}), None);
        assert!(empty.is_empty());
    }
}
