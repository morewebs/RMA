//! Kilo Code is a built-in App that speaks ACP over stdio.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use openremote_acp::AcpHarnessConfig;
use openremote_core::model::PermissionWord;
use openremote_harness::paths::{app_command, home_dir, under, which};
use openremote_harness::{DriverError, ModelDescriptor, Resolution, kill_tree};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

pub const ID: &str = "kilo";
pub const NAME: &str = "Kilo Code";

pub fn modes() -> Vec<PermissionWord> {
    [
        ("code", "Code"),
        ("ask", "Ask"),
        ("debug", "Debug"),
        ("orchestrator", "Orchestrator"),
        ("plan", "Plan"),
    ]
    .map(|(id, label)| PermissionWord::native(id, label))
    .into()
}

/// Ask the CLI for its provider/model IDs and variants without creating a
/// blank Kilo session in the user's native history or sending a model prompt.
pub async fn models(resolution: &Resolution) -> Result<Vec<ModelDescriptor>, DriverError> {
    let mut command = match resolution {
        Resolution::Executable(path) => app_command(path),
        Resolution::NodeScript { node, script } => {
            let mut command = app_command(node);
            command.arg(script);
            command
        }
        Resolution::Unavailable => {
            return Err(DriverError::Spawn("Kilo Code CLI not found".into()));
        }
    };
    // This is a machine-wide catalog. Don't pick up the daemon launch
    // folder's project config in other chats.
    if let Some(home) = home_dir().filter(|home| home.is_absolute() && home.is_dir()) {
        command.current_dir(home);
    }
    listed_by(command).await
}

/// What the CLI that `command` starts lists. It has no arguments yet.
pub(crate) async fn listed_by(mut command: Command) -> Result<Vec<ModelDescriptor>, DriverError> {
    command
        .args(["models", "--verbose"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let fail = |reason: &str| DriverError::Spawn(format!("Kilo Code models: {reason}"));
    let mut child = command.spawn().map_err(|error| fail(&error.to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| fail("stdout not piped"))?;
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut output = Vec::new();
    let result = tokio::time::timeout(Duration::from_secs(25), async {
        stdout.take(LIMIT + 1).read_to_end(&mut output).await?;
        if output.len() as u64 > LIMIT {
            return Err(fail("catalog exceeded the size limit"));
        }
        let status = child.wait().await?;
        if !status.success() {
            return Err(fail(&format!("exited with {status}")));
        }
        Ok(())
    })
    .await;
    match result {
        Ok(Ok(())) => parse_models(&String::from_utf8_lossy(&output)),
        Ok(Err(error)) => {
            kill_tree(&mut child).await;
            Err(error)
        }
        Err(_) => {
            kill_tree(&mut child).await;
            Err(fail("timed out"))
        }
    }
}

fn parse_models(mut output: &str) -> Result<Vec<ModelDescriptor>, DriverError> {
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while !output.trim().is_empty() {
        let (line, rest) = output.split_once('\n').unwrap_or((output, ""));
        output = rest;
        let id = line.trim();
        let Some((provider, name)) = id.split_once('/') else {
            continue;
        };
        if provider.is_empty()
            || name.is_empty()
            || id.contains(char::is_whitespace)
            || openremote_core::model::validate_model_id(id).is_err()
            || !output.trim_start().starts_with('{')
        {
            continue;
        }
        // Each verbose record is a CLI id line followed by one JSON object.
        let mut stream = serde_json::Deserializer::from_str(output).into_iter::<Value>();
        let Some(Ok(meta)) = stream.next() else {
            return Err(DriverError::Protocol(
                "invalid Kilo Code model catalog".into(),
            ));
        };
        output = &output[stream.byte_offset()..];
        if meta.get("providerID").and_then(Value::as_str) != Some(provider)
            || meta.get("id").and_then(Value::as_str) != Some(name)
            || !seen.insert(id)
        {
            continue;
        }
        let text = |pointer| {
            meta.pointer(pointer)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(String::from)
        };
        models.push(ModelDescriptor {
            model: id.to_owned(),
            display_name: text("/name"),
            resolved_model: None,
            reasoning_efforts: meta
                .get("variants")
                .and_then(Value::as_object)
                .map(|variants| variants.keys().cloned().collect())
                .unwrap_or_default(),
            is_default: false,
            detail: Some(provider.to_owned()),
            note: None,
        });
    }
    if models.is_empty() {
        return Err(DriverError::Protocol(
            "Kilo Code returned no model metadata. Check provider setup on this machine.".into(),
        ));
    }
    Ok(models)
}

pub fn config() -> AcpHarnessConfig {
    AcpHarnessConfig {
        id: ID.into(),
        label: NAME.into(),
        command: "kilo".into(),
        args: vec!["acp".into()],
        env: Default::default(),
        icon: None,
    }
}

pub fn resolve(override_path: Option<&Path>) -> Resolution {
    if let Some(path) = override_path {
        return openremote_acp::resolve_command("kilo", Some(path));
    }

    let binary = if cfg!(windows) { "kilo.exe" } else { "kilo" };
    // The official Unix installer and RMA's Windows installer use this
    // location. Check it even when the running daemon has not inherited it.
    let installed = home_dir()
        .filter(|home| home.is_absolute())
        .map(|home| under(&home, &[".kilo", "bin", binary]))
        .filter(|path| path.is_file());
    if let Some(path) = which(binary).or(installed) {
        return Resolution::Executable(path);
    }

    #[cfg(windows)]
    if let Some(node) = which("node.exe") {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let default_prefix =
            std::env::var_os("APPDATA").map(|dir| std::path::PathBuf::from(dir).join("npm"));
        if let Some(script) = npm_launcher(std::env::split_paths(&path).chain(default_prefix)) {
            return Resolution::NodeScript { node, script };
        }
    }
    Resolution::Unavailable
}

#[cfg(any(windows, test))]
fn npm_launcher(
    prefixes: impl IntoIterator<Item = std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    // npm installs shell wrappers on Windows. Run Kilo's own Node launcher
    // directly so it can pick the right binary without starting a shell.
    prefixes
        .into_iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| under(&dir, &["node_modules", "@kilocode", "cli", "bin", "kilo"]))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_keeps_provider_ids_and_variants_but_not_request_options() {
        let list = parse_models(concat!(
            "notice\nkilo/vendor/model\r\n{\n",
            r#" "providerID":"kilo","id":"vendor/model","name":"Example","variants":{"high":{},"low":{}},"headers":{"private":"not for RMA"}}"#,
            "\r\nkilo/vendor/plain\r\n",
            r#"{"providerID":"kilo","id":"vendor/plain","name":"Plain"}"#,
        )).unwrap();
        assert_eq!(list[0].model, "kilo/vendor/model");
        assert_eq!(list[0].display_name.as_deref(), Some("Example"));
        assert_eq!(list[0].reasoning_efforts, ["high", "low"]);
        assert!(list[1].reasoning_efforts.is_empty());
        assert!(
            !serde_json::to_string(&list)
                .unwrap()
                .contains("not for RMA")
        );
        assert!(parse_models("not a catalog").is_err());
    }

    #[test]
    fn launch_contract_matches_kilo_acp_and_overrides_are_authoritative() {
        let config = config();
        config.validate().unwrap();
        assert_eq!(config.command, "kilo");
        assert_eq!(config.args, ["acp"]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kilo");
        assert_eq!(resolve(Some(&path)), Resolution::Unavailable);
        std::fs::write(&path, "").unwrap();
        assert_eq!(resolve(Some(&path)), Resolution::Executable(path));
    }

    #[test]
    fn npm_launcher_uses_the_package_script_not_the_shell_shim() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().to_path_buf();
        std::fs::write(prefix.join("kilo.cmd"), "").unwrap();
        assert_eq!(npm_launcher([prefix.clone()]), None);
        let script = under(
            &prefix,
            &["node_modules", "@kilocode", "cli", "bin", "kilo"],
        );
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "").unwrap();
        assert_eq!(npm_launcher([prefix]), Some(script));
    }
}
