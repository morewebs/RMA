//! Microsoft Freehand (`microsoft/FreeHand`) built-in App backend.
//!
//! Freehand exposes ACP v1 over stdio (`freehand [--model <m>] [--effort <e>] acp`),
//! `freehand login --no-browser` for ChatGPT sign-in, `freehand status`, and
//! `freehand models`. Because upstream Freehand requires POSIX `bash` and blocks
//! native `win32`, on Windows this module transparently detects and bridges a
//! WSL2 installation via `wsl.exe` while supporting native execution on macOS,
//! Linux, and test overrides.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use openremote_core::fsx::write_private;
use openremote_harness::paths::{app_command, home_dir, under, which};
use openremote_harness::{AccountLaunch, DriverError, ModelDescriptor, Resolution, SpawnOptions};
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::mpsc;

mod connection;

pub const ID: &str = "freehand";
pub const NAME: &str = "Freehand";

/// Freehand's documented `--effort` choices (`cli.py`).
const EFFORT_LEVELS: &[&str] = &["none", "low", "medium", "high", "xhigh", "max"];
const ALLOWED_HOME_FILES: &[&str] = &["config.json", "auth.json", "models.json"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FreehandTarget {
    Native(Resolution),
    #[cfg(any(windows, test))]
    Wsl {
        wsl: PathBuf,
        binary: String,
    },
    Unavailable,
}

impl FreehandTarget {
    pub fn is_available(&self) -> bool {
        match self {
            Self::Native(res) => res.is_available(),
            #[cfg(any(windows, test))]
            Self::Wsl { wsl, binary } => !binary.is_empty() && !wsl.as_os_str().is_empty(),
            Self::Unavailable => false,
        }
    }

    pub fn display_path(&self) -> Option<String> {
        match self {
            Self::Native(Resolution::Executable(p)) => Some(p.display().to_string()),
            Self::Native(Resolution::NodeScript { node, script }) => {
                Some(format!("{} {}", node.display(), script.display()))
            }
            Self::Native(Resolution::Unavailable) | Self::Unavailable => None,
            #[cfg(any(windows, test))]
            Self::Wsl { binary, .. } => Some(format!("{binary} (WSL2)")),
        }
    }

    pub fn resolution(&self) -> Option<&Resolution> {
        match self {
            Self::Native(res) => Some(res),
            _ => None,
        }
    }

    pub fn is_wsl(&self) -> bool {
        match self {
            #[cfg(any(windows, test))]
            Self::Wsl { .. } => true,
            _ => false,
        }
    }

    pub fn command(&self, args: &[String]) -> Result<Command, DriverError> {
        let mut command = match self {
            Self::Native(Resolution::Executable(path)) => app_command(path),
            Self::Native(Resolution::NodeScript { node, script }) => {
                let mut cmd = app_command(node);
                cmd.arg(script);
                cmd
            }
            #[cfg(any(windows, test))]
            Self::Wsl { wsl, binary } => {
                let mut cmd = Command::new(wsl);
                cmd.arg("--").arg(binary);
                cmd
            }
            Self::Native(Resolution::Unavailable) | Self::Unavailable => {
                return Err(DriverError::Spawn("Freehand CLI not found".into()));
            }
        };
        command.args(args);
        #[cfg(windows)]
        command.creation_flags(openremote_harness::creation_flags());
        Ok(command)
    }

    /// `args` on one added account and on nothing else.
    pub(crate) fn account_command(
        &self,
        launch: &AccountLaunch,
        args: &[String],
    ) -> Result<Command, DriverError> {
        let args = [launch.args.as_slice(), args].concat();
        #[cfg(any(windows, test))]
        if let Self::Wsl { wsl, binary } = self {
            // Linux has variables of its own, which Windows cannot take away.
            let set = |name: &str| {
                let env = launch.env.iter().map(|(name, _)| name);
                let mut names = env.chain(launch.secret.iter().map(|(name, _)| name));
                names.any(|given| given == name)
            };
            let mut command = Command::new(wsl);
            command.args(["--", "env"]);
            for name in launch.remove_env.iter().filter(|name| !set(name)) {
                command.args(["-u", name.as_str()]);
            }
            command.arg(binary).args(args);
            launch.apply(&mut command);
            let listed = std::env::var("WSLENV").unwrap_or_default();
            command.env("WSLENV", wsl_variables(&listed, launch));
            #[cfg(windows)]
            command.creation_flags(openremote_harness::creation_flags());
            return Ok(command);
        }
        let mut command = self.command(&args)?;
        launch.apply(&mut command);
        Ok(command)
    }
}

/// `WSLENV` for an account: what was `listed`, without what the account
/// removes or sets anew, and what it sets. `/p` has WSL translate a path.
#[cfg(any(windows, test))]
fn wsl_variables(listed: &str, launch: &AccountLaunch) -> String {
    let home = launch.home.to_string_lossy();
    let mut given = launch
        .env
        .iter()
        .map(|(name, value)| (name.as_str(), value.starts_with(&*home)))
        .collect::<Vec<_>>();
    given.extend(launch.secret.iter().map(|(name, _)| (name.as_str(), false)));
    let kept = listed.split(':').filter(|part| {
        let name = part.split('/').next().unwrap_or(part);
        !name.is_empty()
            && !launch.remove_env.iter().any(|gone| gone == name)
            && !given.iter().any(|(set, _)| *set == name)
    });
    let mut parts = kept.map(str::to_owned).collect::<Vec<_>>();
    parts.extend(given.iter().map(|(name, path)| match path {
        true => format!("{name}/p"),
        false => (*name).to_owned(),
    }));
    parts.join(":")
}

/// Freehand on this system itself, by looking at files. On Windows it may
/// also be inside WSL, which is a separate question: see [`wsl`].
pub fn resolve(override_path: Option<&Path>) -> FreehandTarget {
    if let Some(path) = override_path {
        let res = openremote_acp::resolve_command(ID, Some(path));
        return if res.is_available() {
            FreehandTarget::Native(res)
        } else {
            FreehandTarget::Unavailable
        };
    }

    let binary = if cfg!(windows) {
        "freehand.exe"
    } else {
        "freehand"
    };
    which(binary)
        .or_else(|| {
            let home = home_dir().filter(|home| home.is_absolute())?;
            [
                under(&home, &[".local", "bin", binary]),
                under(&home, &[".freehand", "bin", binary]),
            ]
            .into_iter()
            .find(|p| p.is_file())
        })
        .map_or(FreehandTarget::Unavailable, |path| {
            FreehandTarget::Native(Resolution::Executable(path))
        })
}

/// `wsl.exe`, where there is one to look into.
pub fn wsl() -> Option<PathBuf> {
    if cfg!(windows) {
        which("wsl.exe")
    } else {
        None
    }
}

/// The Freehand at `binary` inside WSL.
pub fn in_wsl(wsl: &Path, binary: &str) -> FreehandTarget {
    #[cfg(any(windows, test))]
    return FreehandTarget::Wsl {
        wsl: wsl.to_path_buf(),
        binary: binary.to_string(),
    };
    #[cfg(not(any(windows, test)))]
    {
        let _ = (wsl, binary);
        FreehandTarget::Unavailable
    }
}

/// Whether WSL is up already. Listing what runs starts nothing; any command
/// inside WSL would boot its virtual machine.
pub async fn wsl_is_running(wsl: &Path) -> bool {
    let mut cmd = Command::new(wsl);
    cmd.args(["--list", "--running", "--quiet"])
        .env("WSL_UTF8", "1");
    matches!(wsl_output(cmd, Duration::from_secs(4)).await, Some((true, text)) if !text.trim().is_empty())
}

/// Look for Freehand inside WSL, starting WSL if it is not up. `None` when it
/// did not answer in time, `Some(None)` when Freehand is not there.
pub async fn look_in_wsl(wsl: &Path, limit: Duration) -> Option<Option<String>> {
    let mut cmd = Command::new(wsl);
    cmd.args([
        "--",
        "sh",
        "-lc",
        "command -v freehand 2>/dev/null || { [ -x \"$HOME/.local/bin/freehand\" ] && printf '%s\\n' \"$HOME/.local/bin/freehand\"; }",
    ]);
    let (ok, text) = wsl_output(cmd, limit).await?;
    let path = text.lines().next().unwrap_or_default().trim();
    Some(
        (ok && path.starts_with('/') && !path.chars().any(char::is_control))
            .then(|| path.to_string()),
    )
}

async fn wsl_output(mut cmd: Command, limit: Duration) -> Option<(bool, String)> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    let output = tokio::time::timeout(limit, cmd.output()).await.ok()?.ok()?;
    Some((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    ))
}

/// Copies the setup of the Freehand inside WSL, and no login, to the folder
/// `to` on this system. What was there before goes.
pub(crate) async fn mirror_setup(target: &FreehandTarget, to: &Path) -> Result<(), String> {
    #[cfg(any(windows, test))]
    if let FreehandTarget::Wsl { wsl, .. } = target {
        const SCRIPT: &str = r#"from="${FREEHAND_HOME:-$HOME/.freehand}"
to="$1"
rm -rf "$to.new" && mkdir -p "$to.new" || exit 1
for name in config.json AGENTS.md skills; do
  [ ! -e "$from/$name" ] || cp -RL "$from/$name" "$to.new/$name" || :
done
[ ! -d "$HOME/.agents/skills" ] || cp -RL "$HOME/.agents/skills" "$to.new/agents-skills" || :
rm -rf "$to" && mv "$to.new" "$to"
"#;
        let failed = "Couldn't bring your Freehand settings from WSL into the account.";
        let to = windows_to_wsl_path(to).ok_or(failed)?;
        let mut command = Command::new(wsl);
        // Not `--`, which hands the script to a shell of its own first.
        command.args(["--exec", "sh", "-c", SCRIPT, "sh", to.as_str()]);
        return match wsl_output(command, Duration::from_secs(20)).await {
            Some((true, _)) => Ok(()),
            _ => Err(failed.into()),
        };
    }
    let _ = (target, to);
    Ok(())
}

/// Translate a Windows drive path (`C:\Users\...` or `\\?\C:\Users\...`) to `/mnt/c/Users/...`.
pub fn windows_to_wsl_path(path: &Path) -> Option<String> {
    let raw = path.to_str()?;
    if raw.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
        return None;
    }
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = &trimmed[2..];
        let posix_rest = rest.replace('\\', "/");
        if posix_rest.is_empty() {
            return Some(format!("/mnt/{drive}"));
        }
        if posix_rest.starts_with('/') {
            return Some(format!("/mnt/{drive}{posix_rest}"));
        }
        return None;
    }
    if trimmed.starts_with('/') {
        return Some(trimmed.to_string());
    }
    None
}

/// Spawn a Freehand ACP session (`freehand [--model <m>] [--effort <e>] acp`).
pub async fn spawn(
    target: &FreehandTarget,
    mut opts: SpawnOptions,
) -> Result<
    (
        openremote_acp::Driver,
        mpsc::Receiver<openremote_harness::DriverEvent>,
    ),
    DriverError,
> {
    let connection = opts
        .endpoint
        .take()
        .map(|endpoint| connection::apply(&endpoint, target.is_wsl()))
        .transpose()?
        .unwrap_or_default();
    let mut args = connection.args.clone();
    if let Some(model) = opts
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        openremote_core::validate_argv_word(model)
            .map_err(|why| DriverError::Spawn(format!("--model {model:?}: {why}")))?;
        args.push("--model".to_string());
        args.push(model.to_string());
    }
    if let Some(effort) = opts
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        openremote_core::validate_argv_word(effort)
            .map_err(|why| DriverError::Spawn(format!("--effort {effort:?}: {why}")))?;
        args.push("--effort".to_string());
        args.push(effort.to_string());
    }
    args.push("acp".to_string());

    let mut command = match &opts.account {
        Some(account) => target.account_command(account, &args)?,
        None => target.command(&args)?,
    };
    connection.set_env(&mut command);
    let acp_cwd = if target.is_wsl() {
        let translated = windows_to_wsl_path(&opts.cwd).ok_or_else(|| {
            DriverError::Spawn(format!(
                "Cannot translate workspace path {} for WSL2 Freehand",
                opts.cwd.display()
            ))
        })?;
        for server in &mut opts.mcp_servers {
            let server_path = Path::new(&server.command);
            if let Some(wsl_cmd) = windows_to_wsl_path(server_path) {
                server.command = wsl_cmd;
            }
        }
        Some(PathBuf::from(translated))
    } else {
        command.current_dir(&opts.cwd);
        None
    };

    openremote_acp::Driver::spawn_command_with(NAME, command, opts, acp_cwd, true).await
}

pub async fn run_captured(
    target: &FreehandTarget,
    args: &[&str],
    timeout: Duration,
) -> Option<(bool, String, String)> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    let mut command = target.command(&owned).ok()?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(timeout, command.output())
        .await
        .ok()?
        .ok()?;
    Some((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

pub async fn probe_version(target: &FreehandTarget) -> Option<String> {
    let (ok, stdout, stderr) = run_captured(target, &["--version"], Duration::from_secs(5)).await?;
    if !ok && stdout.trim().is_empty() && stderr.trim().is_empty() {
        return None;
    }
    parse_version(&format!("{stdout}\n{stderr}"))
}

fn parse_version(text: &str) -> Option<String> {
    for token in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 3
            && parts
                .iter()
                .take(3)
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(token.to_string());
        }
    }
    None
}

/// Probe Freehand sign-in status: returns `(signed_in, using_api_key)`.
pub async fn probe_status(target: &FreehandTarget) -> (Option<bool>, bool) {
    if !target.is_available() {
        return (None, false);
    }
    let Some((_, stdout, stderr)) = run_captured(target, &["status"], Duration::from_secs(6)).await
    else {
        return (None, false);
    };
    parse_status(&format!("{stdout}\n{stderr}"))
}

pub(crate) fn parse_status(text: &str) -> (Option<bool>, bool) {
    let lower = text.to_ascii_lowercase();
    let has_chatgpt =
        lower.contains("signed in with chatgpt") && !lower.contains("not signed in with chatgpt");
    let has_copilot = lower.contains("github copilot: configured");
    let has_api_key = lower.contains("api key ") && !lower.contains("no api keys");

    if has_chatgpt || has_copilot {
        return (Some(true), false);
    }
    if has_api_key {
        return (Some(false), true);
    }
    if lower.contains("not signed in with chatgpt") {
        return (Some(false), false);
    }
    (None, false)
}

/// Query Freehand's model list (`freehand models`). Returns an empty list if
/// no provider credentials are configured yet rather than failing.
pub async fn models(target: &FreehandTarget) -> Result<Vec<ModelDescriptor>, DriverError> {
    let Some((ok, stdout, stderr)) =
        run_captured(target, &["models"], Duration::from_secs(20)).await
    else {
        return Err(DriverError::Protocol("freehand models timed out".into()));
    };
    let default_model = default_model(target).await.map(|(m, _)| m);
    if !ok {
        let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
        if combined.contains("not signed in")
            || combined.contains("api key")
            || combined.contains("credentials")
            || combined.contains("login")
        {
            return Ok(Vec::new());
        }
        return Err(DriverError::Harness(format!(
            "freehand models failed: {}",
            stderr.trim()
        )));
    }
    Ok(parse_models_output(&stdout, default_model.as_deref()))
}

pub(crate) fn parse_models_output(
    stdout: &str,
    default_model: Option<&str>,
) -> Vec<ModelDescriptor> {
    let efforts: Vec<String> = EFFORT_LEVELS.iter().map(|s| (*s).to_string()).collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in stdout.lines() {
        let id = raw.trim();
        if id.is_empty()
            || id.contains(char::is_whitespace)
            || openremote_core::model::validate_model_id(id).is_err()
            || !seen.insert(id.to_string())
        {
            continue;
        }
        out.push(ModelDescriptor {
            model: id.to_string(),
            display_name: None,
            resolved_model: None,
            reasoning_efforts: efforts.clone(),
            is_default: default_model == Some(id),
            detail: None,
            note: None,
        });
    }
    out
}

/// Freehand's local home directory (`$FREEHAND_HOME` or `~/.freehand`) when native.
pub fn native_home_dir() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("FREEHAND_HOME") {
        let text = raw.to_string_lossy();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    home_dir().map(|h| h.join(".freehand"))
}

pub fn native_default_model(target: &FreehandTarget) -> Option<(String, Option<String>)> {
    if target.is_wsl() {
        return None;
    }
    let home = native_home_dir()?;
    let bytes = std::fs::read(home.join("config.json")).ok()?;
    parse_default_model_bytes(&bytes)
}

pub async fn default_model(target: &FreehandTarget) -> Option<(String, Option<String>)> {
    let bytes = read_home_file(target, "config.json").await.ok()??;
    parse_default_model_bytes(&bytes)
}

fn parse_default_model_bytes(bytes: &[u8]) -> Option<(String, Option<String>)> {
    let config: Value = serde_json::from_slice(bytes).ok()?;
    let model = config
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let effort = config
        .get("reasoning_effort")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    Some((model, effort))
}

fn validate_home_file(rel: &str) -> Result<&'static str, String> {
    ALLOWED_HOME_FILES
        .iter()
        .copied()
        .find(|allowed| *allowed == rel)
        .ok_or_else(|| format!("unsupported Freehand file '{rel}'"))
}

/// Read an allowlisted file under Freehand's home directory (`~/.freehand/`),
/// supporting both native filesystems and WSL2.
pub async fn read_home_file(target: &FreehandTarget, rel: &str) -> Result<Option<Vec<u8>>, String> {
    let rel = validate_home_file(rel)?;
    if target.is_wsl() {
        #[cfg(any(windows, test))]
        if let FreehandTarget::Wsl { wsl, .. } = target {
            return read_wsl_home_file(wsl, rel).await;
        }
    }
    let Some(home) = native_home_dir() else {
        return Ok(None);
    };
    let path = home.join(rel);
    match tokio::fs::read(&path).await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("could not read {}: {err}", path.display())),
    }
}

/// Write an allowlisted file under Freehand's home directory (`~/.freehand/`),
/// preserving `0600` permissions when `private` is true.
pub async fn write_home_file(
    target: &FreehandTarget,
    rel: &str,
    bytes: &[u8],
    private: bool,
) -> Result<(), String> {
    let rel = validate_home_file(rel)?;
    if target.is_wsl() {
        #[cfg(any(windows, test))]
        if let FreehandTarget::Wsl { wsl, .. } = target {
            return write_wsl_home_file(wsl, rel, bytes, private).await;
        }
    }
    let home = native_home_dir()
        .ok_or_else(|| "could not determine Freehand home directory".to_string())?;
    let path = home.join(rel);
    if private {
        write_private(&path, bytes).map_err(|e| format!("could not write {}: {e}", path.display()))
    } else {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        }
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|e| format!("could not write {}: {e}", path.display()))
    }
}

#[cfg(any(windows, test))]
async fn read_wsl_home_file(wsl: &Path, rel: &str) -> Result<Option<Vec<u8>>, String> {
    const SCRIPT: &str = r#"import os, sys
from pathlib import Path
home = Path(os.environ.get('FREEHAND_HOME') or (Path.home() / '.freehand'))
p = home / sys.argv[1]
if not p.is_file():
    sys.exit(3)
sys.stdout.buffer.write(p.read_bytes())
"#;
    let mut cmd = Command::new(wsl);
    cmd.args(["--", "python3", "-c", SCRIPT, rel])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    let output = tokio::time::timeout(Duration::from_secs(6), cmd.output())
        .await
        .map_err(|_| "timed out reading Freehand settings from WSL2".to_string())?
        .map_err(|e| format!("could not run wsl.exe: {e}"))?;
    match output.status.code() {
        Some(0) => Ok(Some(output.stdout)),
        Some(3) => Ok(None),
        _ => Err(format!(
            "could not read Freehand {rel} in WSL2: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

#[cfg(any(windows, test))]
async fn write_wsl_home_file(
    wsl: &Path,
    rel: &str,
    bytes: &[u8],
    private: bool,
) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const SCRIPT: &str = r#"import os, sys
from pathlib import Path
home = Path(os.environ.get('FREEHAND_HOME') or (Path.home() / '.freehand'))
home.mkdir(parents=True, exist_ok=True, mode=0o700)
p = home / sys.argv[1]
private = sys.argv[2] == '1'
data = sys.stdin.buffer.read()
tmp = p.with_name(f'.{p.name}.{os.getpid()}.tmp')
flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC
mode = 0o600 if private else 0o644
fd = os.open(tmp, flags, mode)
with os.fdopen(fd, 'wb') as f:
    f.write(data)
    f.flush()
    os.fsync(f.fileno())
os.replace(tmp, p)
if private:
    os.chmod(p, 0o600)
"#;
    let mut cmd = Command::new(wsl);
    cmd.args([
        "--",
        "python3",
        "-c",
        SCRIPT,
        rel,
        if private { "1" } else { "0" },
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not run wsl.exe: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(bytes)
            .await
            .map_err(|e| format!("failed to write Freehand {rel} to WSL2: {e}"))?;
    }
    let mut stderr = child.stderr.take();
    let status = tokio::time::timeout(Duration::from_secs(6), child.wait())
        .await
        .map_err(|_| "timed out writing Freehand settings to WSL2".to_string())?
        .map_err(|e| format!("failed waiting for wsl.exe: {e}"))?;
    if !status.success() {
        let mut err_buf = Vec::new();
        if let Some(ref mut s) = stderr {
            let _ = s.read_to_end(&mut err_buf).await;
        }
        return Err(format!(
            "could not write Freehand {rel} in WSL2: {}",
            String::from_utf8_lossy(&err_buf).trim()
        ));
    }
    Ok(())
}

/// Build a `login --no-browser` command for Freehand (native or WSL2).
pub fn login_command(target: &FreehandTarget) -> Result<Command, String> {
    let mut cmd = target
        .command(&["login".to_string(), "--no-browser".to_string()])
        .map_err(|e| e.to_string())?;
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_windows_drive_paths_for_wsl() {
        assert_eq!(
            windows_to_wsl_path(Path::new(r"C:\Users\moreweb\repo")),
            Some("/mnt/c/Users/moreweb/repo".to_string())
        );
        assert_eq!(
            windows_to_wsl_path(Path::new(r"\\?\D:\Work\proj")),
            Some("/mnt/d/Work/proj".to_string())
        );
        assert_eq!(
            windows_to_wsl_path(Path::new("C:/dev/app")),
            Some("/mnt/c/dev/app".to_string())
        );
        assert_eq!(windows_to_wsl_path(Path::new("relative/path")), None);
        assert_eq!(windows_to_wsl_path(Path::new(r"\\server\share")), None);
    }

    #[test]
    fn wsl_is_told_of_the_accounts_variables_and_no_other_credential() {
        let launch = AccountLaunch {
            home: r"C:\made-up\one".into(),
            env: vec![("FREEHAND_HOME".into(), r"C:\made-up\one".into())],
            remove_env: vec!["OPENAI_API_KEY".into()],
            ..Default::default()
        };
        assert_eq!(
            wsl_variables("EDITOR/u:OPENAI_API_KEY:FREEHAND_HOME/u", &launch),
            "EDITOR/u:FREEHAND_HOME/p"
        );
        assert_eq!(wsl_variables("", &launch), "FREEHAND_HOME/p");
    }

    #[test]
    fn parses_freehand_status_variants() {
        assert_eq!(
            parse_status("Signed in with ChatGPT as user@example.com\nNo API keys"),
            (Some(true), false)
        );
        assert_eq!(
            parse_status(
                "Not signed in with ChatGPT (`freehand login`).\nAPI key OPENAI_API_KEY: saved"
            ),
            (Some(false), true)
        );
        assert_eq!(
            parse_status("Not signed in with ChatGPT (`freehand login`).\nNo API keys"),
            (Some(false), false)
        );
        assert_eq!(parse_status("fixture-agent 1.0.0"), (None, false));
    }

    #[test]
    fn parses_freehand_models_output() {
        let list = parse_models_output(
            "gpt-6-astra\ngpt-6.1-sol\nwith spaces ignored\ngpt-6-astra\n",
            Some("gpt-6.1-sol"),
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].model, "gpt-6-astra");
        assert!(!list[0].is_default);
        assert_eq!(list[1].model, "gpt-6.1-sol");
        assert!(list[1].is_default);
        assert_eq!(list[1].reasoning_efforts, EFFORT_LEVELS);
    }
}
