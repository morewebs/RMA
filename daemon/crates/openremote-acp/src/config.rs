//! Declarative ACP harness configuration (`<data_dir>/acp-harnesses.json`)
//! and built-in presets.
//!
//! Each entry names a stable harness id, human label, executable command,
//! static startup arguments, optional environment overrides, and an optional
//! icon identifier. Built-in harness ids are reserved so a declarative entry
//! can never shadow one of the six native drivers.

use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use openremote_harness::Resolution;
use openremote_harness::paths::which;
use serde::{Deserialize, Serialize};

/// File name under the daemon's data directory for user-declared ACP apps.
pub const ACP_HARNESSES_FILE: &str = "acp-harnesses.json";

/// Built-in harness ids that an ACP config entry may never claim.
pub const RESERVED_HARNESS_IDS: &[&str] = &[
    "claude", "codex", "grok", "pi", "opencode", "agy", "muse", "freehand",
];

/// Hard cap on `acp-harnesses.json` size so a corrupt file cannot exhaust memory.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
const MAX_ID_LEN: usize = 64;
const MAX_LABEL_LEN: usize = 128;
const MAX_COMMAND_LEN: usize = 1024;
const MAX_ARGS: usize = 128;
const MAX_ARG_LEN: usize = 4096;
const MAX_ENV_ENTRIES: usize = 128;
const MAX_ENV_KEY_LEN: usize = 256;
const MAX_ENV_VAL_LEN: usize = 32 * 1024;
const MAX_ICON_LEN: usize = 256;

/// Declarative specification for one ACP-speaking CLI app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpHarnessConfig {
    /// Stable identifier used in API routes and session records.
    pub id: String,
    /// Human-readable display label shown in app pickers.
    pub label: String,
    /// Executable name resolved via PATH, or an absolute executable path.
    pub command: String,
    /// Static CLI arguments appended when launching the ACP process.
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment variables passed to the spawned ACP child process.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Optional icon identifier or asset key for the UI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Failures when loading or validating `acp-harnesses.json`.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read ACP config at {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "ACP config at {} is {bytes} bytes, above the {limit}-byte limit",
        path.display()
    )]
    TooLarge {
        path: PathBuf,
        bytes: u64,
        limit: u64,
    },
    #[error("invalid JSON in ACP config at {}: {source}", path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("ACP id '{0}' is reserved for a built-in App")]
    ReservedId(String),
    #[error("duplicate ACP id '{0}'")]
    DuplicateId(String),
    #[error("invalid ACP App '{id}': {reason}")]
    Invalid { id: String, reason: String },
}

/// Accept either a bare JSON array or `{ "harnesses": [...] }` on disk.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawConfigFile {
    List(Vec<AcpHarnessConfig>),
    Wrapped { harnesses: Vec<AcpHarnessConfig> },
}

impl AcpHarnessConfig {
    /// Validate every field of this config entry before storing or spawning.
    pub fn validate(&self) -> Result<(), ConfigError> {
        validate_id(&self.id)?;
        validate_label(&self.id, &self.label)?;
        validate_command(&self.id, &self.command)?;
        validate_args(&self.id, &self.args)?;
        validate_env(&self.id, &self.env)?;
        if let Some(icon) = self.icon.as_deref() {
            validate_icon(&self.id, icon)?;
        }
        Ok(())
    }

    /// Resolve this entry's executable path. An explicit override wins so tests
    /// can inject a mock ACP binary without touching PATH.
    pub fn resolve(&self, override_path: Option<&Path>) -> Resolution {
        resolve_command(&self.command, override_path)
    }

    /// Whether this is an App RMA knows: a preset, or built in. An entry the
    /// person wrote may use any ID, so its command and arguments count too.
    /// Where the command is on this machine does not matter.
    pub fn is_known_app(&self) -> bool {
        let same = |command: &str, args: &[String]| {
            let name = Path::new(&self.command).file_stem();
            name.is_some_and(|name| name == command) && self.args == args
        };
        if self.id == "kilo" {
            return same("kilo", &["acp".to_string()]);
        }
        find_preset(&self.id).is_some_and(|preset| same(&preset.command, &preset.args))
    }
}

/// Path to `acp-harnesses.json` inside `data_dir`.
pub fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join(ACP_HARNESSES_FILE)
}

/// Whether `id` matches one of the reserved built-in harness ids
/// (case-insensitively so casing cannot bypass the check).
pub fn is_reserved_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    RESERVED_HARNESS_IDS
        .iter()
        .any(|&reserved| reserved == lower)
}

/// Built-in preset definitions for common ACP-capable CLIs.
///
/// OpenCode's ACP preset uses id `opencode-acp` rather than `opencode` because
/// `opencode` is reserved for the native built-in OpenCode driver.
pub fn builtin_presets() -> Vec<AcpHarnessConfig> {
    vec![
        AcpHarnessConfig {
            id: "opencode-acp".to_string(),
            label: "OpenCode (ACP)".to_string(),
            command: "opencode".to_string(),
            args: vec!["acp".to_string()],
            env: BTreeMap::new(),
            icon: Some("opencode".to_string()),
        },
        AcpHarnessConfig {
            id: "cursor-agent".to_string(),
            label: "Cursor Agent".to_string(),
            command: "cursor-agent".to_string(),
            args: vec!["acp".to_string()],
            env: BTreeMap::new(),
            icon: Some("cursor".to_string()),
        },
        AcpHarnessConfig {
            id: "copilot".to_string(),
            label: "GitHub Copilot".to_string(),
            command: "copilot".to_string(),
            args: vec!["--acp".to_string()],
            env: BTreeMap::new(),
            icon: Some("copilot".to_string()),
        },
        AcpHarnessConfig {
            id: "hermes".to_string(),
            label: "Hermes".to_string(),
            command: "hermes".to_string(),
            args: vec!["acp".to_string()],
            env: BTreeMap::new(),
            icon: Some("hermes".to_string()),
        },
    ]
}

/// Look up a built-in ACP preset by its id.
pub fn find_preset(id: &str) -> Option<AcpHarnessConfig> {
    builtin_presets().into_iter().find(|preset| preset.id == id)
}

/// Load and validate `<data_dir>/acp-harnesses.json`.
///
/// Returns an empty list when the file does not exist yet.
pub fn load_from_data_dir(data_dir: &Path) -> Result<Vec<AcpHarnessConfig>, ConfigError> {
    load_from_path(&config_path(data_dir))
}

/// Load and validate an ACP config file from an explicit path.
///
/// Missing files return `Ok(Vec::new())`. Reading is capped at
/// `MAX_CONFIG_BYTES` via `Read::take` so size checks cannot race file growth.
pub fn load_from_path(path: &Path) -> Result<Vec<AcpHarnessConfig>, ConfigError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(ConfigError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(ConfigError::TooLarge {
            path: path.to_path_buf(),
            bytes: bytes.len() as u64,
            limit: MAX_CONFIG_BYTES,
        });
    }
    let raw: RawConfigFile =
        serde_json::from_slice(&bytes).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
    let configs = match raw {
        RawConfigFile::List(list) => list,
        RawConfigFile::Wrapped { harnesses } => harnesses,
    };
    validate_all(&configs)?;
    Ok(configs)
}

/// Validate a batch of ACP configs and enforce unique ids.
pub fn validate_all(configs: &[AcpHarnessConfig]) -> Result<(), ConfigError> {
    let mut seen = HashSet::with_capacity(configs.len());
    for config in configs {
        config.validate()?;
        if !seen.insert(config.id.as_str()) {
            return Err(ConfigError::DuplicateId(config.id.clone()));
        }
    }
    Ok(())
}

/// Resolve an ACP command to an executable file without running a shell.
///
/// Relative paths (such as `./agent`) are refused because the daemon's own
/// working directory is not a trusted search location. Bare names are looked up
/// only in absolute `PATH` directories.
pub fn resolve_command(command: &str, override_path: Option<&Path>) -> Resolution {
    if let Some(path) = override_path {
        return if path.is_file() {
            Resolution::Executable(path.to_path_buf())
        } else {
            Resolution::Unavailable
        };
    }
    if validate_command("<resolve>", command).is_err() {
        return Resolution::Unavailable;
    }
    let candidate = Path::new(command);
    if candidate.is_absolute() {
        return if candidate.is_file() {
            Resolution::Executable(candidate.to_path_buf())
        } else {
            Resolution::Unavailable
        };
    }
    if let Some(found) = which(command) {
        return Resolution::Executable(found);
    }
    #[cfg(windows)]
    if !command.to_ascii_lowercase().ends_with(".exe") {
        if let Some(found) = which(&format!("{command}.exe")) {
            return Resolution::Executable(found);
        }
    }
    Resolution::Unavailable
}

fn validate_id(id: &str) -> Result<(), ConfigError> {
    if is_reserved_id(id) {
        return Err(ConfigError::ReservedId(id.to_string()));
    }
    if id.is_empty() {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "id must not be empty".to_string(),
        });
    }
    if id.len() > MAX_ID_LEN {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: format!("id exceeds {MAX_ID_LEN} bytes"),
        });
    }
    let bytes = id.as_bytes();
    if !matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9') {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "id must start with a lowercase ASCII letter or digit".to_string(),
        });
    }
    if !bytes
        .iter()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
    {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "id may only contain lowercase ASCII letters, digits, '-' and '_'".to_string(),
        });
    }
    Ok(())
}

fn validate_label(id: &str, label: &str) -> Result<(), ConfigError> {
    if label.trim().is_empty() {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "label must not be empty".to_string(),
        });
    }
    if label.len() > MAX_LABEL_LEN {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: format!("label exceeds {MAX_LABEL_LEN} bytes"),
        });
    }
    if label.chars().any(char::is_control) {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "label must not contain control characters".to_string(),
        });
    }
    Ok(())
}

/// Validate an executable name or absolute executable path.
pub fn validate_command(id: &str, command: &str) -> Result<(), ConfigError> {
    if command.trim().is_empty() {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "command must not be empty".to_string(),
        });
    }
    if command != command.trim() {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "command must not have leading or trailing whitespace".to_string(),
        });
    }
    if command.len() > MAX_COMMAND_LEN {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: format!("command exceeds {MAX_COMMAND_LEN} bytes"),
        });
    }
    if command.starts_with('-') {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "command must not start with '-'".to_string(),
        });
    }
    if command.chars().any(|c| c == '\0' || c.is_control()) {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "command must not contain NUL or control characters".to_string(),
        });
    }
    let has_sep = command.contains('/') || command.contains('\\');
    let path = Path::new(command);
    if has_sep || path.is_absolute() {
        if !path.is_absolute() {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: "command with path separators must be an absolute path".to_string(),
            });
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: "command path must not contain '..' segments".to_string(),
            });
        }
    } else if matches!(command, "." | "..") || command.contains(':') {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "bare command name must be a plain executable filename".to_string(),
        });
    }
    Ok(())
}

/// Validate static startup arguments.
///
/// Unlike user-supplied flag values, static startup arguments legitimately
/// include flags such as `--acp`. Only NUL and line-break characters, length,
/// and count are restricted here; child spawning never invokes a shell.
pub fn validate_args(id: &str, args: &[String]) -> Result<(), ConfigError> {
    if args.len() > MAX_ARGS {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: format!("args count {} exceeds maximum of {MAX_ARGS}", args.len()),
        });
    }
    for (index, arg) in args.iter().enumerate() {
        if arg.len() > MAX_ARG_LEN {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: format!("arg[{index}] exceeds {MAX_ARG_LEN} bytes"),
            });
        }
        if arg.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: format!("arg[{index}] must not contain NUL or newline characters"),
            });
        }
    }
    Ok(())
}

fn validate_env(id: &str, env: &BTreeMap<String, String>) -> Result<(), ConfigError> {
    if env.len() > MAX_ENV_ENTRIES {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: format!(
                "env count {} exceeds maximum of {MAX_ENV_ENTRIES}",
                env.len()
            ),
        });
    }
    for (key, value) in env {
        if key.is_empty() || key.len() > MAX_ENV_KEY_LEN {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: format!("invalid env key length for {key:?}"),
            });
        }
        if key
            .chars()
            .any(|c| c == '=' || c == '\0' || c.is_control() || c.is_whitespace())
        {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: format!("env key {key:?} contains forbidden characters"),
            });
        }
        if value.len() > MAX_ENV_VAL_LEN {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: format!("env value for '{key}' exceeds {MAX_ENV_VAL_LEN} bytes"),
            });
        }
        if value.contains('\0') {
            return Err(ConfigError::Invalid {
                id: id.to_string(),
                reason: format!("env value for '{key}' must not contain NUL"),
            });
        }
    }
    Ok(())
}

fn validate_icon(id: &str, icon: &str) -> Result<(), ConfigError> {
    if icon.trim().is_empty() {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "icon, when present, must not be empty".to_string(),
        });
    }
    if icon.len() > MAX_ICON_LEN {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: format!("icon exceeds {MAX_ICON_LEN} bytes"),
        });
    }
    if icon.chars().any(|c| c == '\0' || c.is_control()) {
        return Err(ConfigError::Invalid {
            id: id.to_string(),
            reason: "icon must not contain NUL or control characters".to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str) -> AcpHarnessConfig {
        AcpHarnessConfig {
            id: id.to_string(),
            label: "Sample Agent".to_string(),
            command: "sample-agent".to_string(),
            args: vec!["--acp".to_string()],
            env: BTreeMap::new(),
            icon: Some("terminal".to_string()),
        }
    }

    #[test]
    fn an_app_is_known_by_its_command_and_not_only_by_its_id() {
        let hermes = find_preset("hermes").unwrap();
        assert!(hermes.is_known_app());
        let mut elsewhere = hermes.clone();
        elsewhere.command = if cfg!(windows) {
            r"C:\tools\hermes.exe".into()
        } else {
            "/opt/tools/hermes".into()
        };
        elsewhere.env.insert("COLOR".into(), "off".into());
        assert!(elsewhere.is_known_app(), "the same App, somewhere else");
        let mut other = hermes.clone();
        other.command = "my-agent".into();
        assert!(!other.is_known_app());
        let mut other = hermes;
        other.args.push("--profile=work".into());
        assert!(!other.is_known_app());

        let mut kilo = sample("kilo");
        assert!(!kilo.is_known_app());
        kilo.command = "kilo".into();
        kilo.args = vec!["acp".into()];
        assert!(kilo.is_known_app());
        assert!(!sample("my-agent").is_known_app());
    }

    #[test]
    fn builtin_presets_cover_expected_clis_and_all_validate() {
        let presets = builtin_presets();
        validate_all(&presets).expect("every built-in preset must validate");
        let summary: Vec<(&str, &str, Vec<&str>)> = presets
            .iter()
            .map(|p| {
                (
                    p.id.as_str(),
                    p.command.as_str(),
                    p.args.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("opencode-acp", "opencode", vec!["acp"]),
                ("cursor-agent", "cursor-agent", vec!["acp"]),
                ("copilot", "copilot", vec!["--acp"]),
                ("hermes", "hermes", vec!["acp"]),
            ]
        );
        assert_eq!(
            find_preset("copilot").expect("preset exists").args,
            vec!["--acp"]
        );
        assert!(find_preset("missing").is_none());
    }

    #[test]
    fn reserved_builtin_ids_are_rejected_regardless_of_case() {
        for reserved in RESERVED_HARNESS_IDS {
            let err = sample(reserved).validate().unwrap_err();
            assert!(
                matches!(err, ConfigError::ReservedId(_)),
                "expected ReservedId for {reserved}, got {err:?}"
            );
            let upper = reserved.to_ascii_uppercase();
            let err = sample(&upper).validate().unwrap_err();
            assert!(
                matches!(err, ConfigError::ReservedId(_)),
                "expected ReservedId for {upper}, got {err:?}"
            );
        }
    }

    #[test]
    fn malformed_ids_commands_args_and_env_are_rejected() {
        for bad_id in ["", " ", "-lead", "_lead", "Upper", "a/b", "../x", "a b"] {
            assert!(
                sample(bad_id).validate().is_err(),
                "id {bad_id:?} should fail"
            );
        }

        for bad_cmd in [
            "",
            "   ",
            " leading",
            "-flag",
            "agent\0bin",
            "agent\nbin",
            "./relative",
            "../escape",
            "sub/agent",
            ".",
            "..",
            "c:relative",
        ] {
            let mut cfg = sample("custom");
            cfg.command = bad_cmd.to_string();
            assert!(cfg.validate().is_err(), "command {bad_cmd:?} should fail");
        }

        #[cfg(windows)]
        {
            let mut cfg = sample("custom");
            cfg.command = r"C:\Program Files\Agent\agent.exe".to_string();
            assert!(cfg.validate().is_ok());
            cfg.command = r"C:\Tools\..\evil.exe".to_string();
            assert!(cfg.validate().is_err());
        }

        #[cfg(unix)]
        {
            let mut cfg = sample("custom");
            cfg.command = "/usr/local/bin/my-agent".to_string();
            assert!(cfg.validate().is_ok());
            cfg.command = "/usr/local/../bin/my-agent".to_string();
            assert!(cfg.validate().is_err());
        }

        for bad_arg in ["a\0b", "a\nb", "a\rb"] {
            let mut cfg = sample("custom");
            cfg.args = vec![bad_arg.to_string()];
            assert!(cfg.validate().is_err(), "arg {bad_arg:?} should fail");
        }

        let mut cfg = sample("custom");
        cfg.env.insert("BAD=KEY".to_string(), "1".to_string());
        assert!(cfg.validate().is_err());

        let mut cfg = sample("custom");
        cfg.env.insert("OK_KEY".to_string(), "bad\0val".to_string());
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn load_from_data_dir_handles_missing_array_wrapped_duplicates_and_size_cap() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Missing file is clean empty state.
        assert!(load_from_data_dir(dir.path()).unwrap().is_empty());

        let path = config_path(dir.path());
        std::fs::write(
            &path,
            r#"[
                {
                    "id": "my-acp",
                    "label": "My ACP App",
                    "command": "my-acp-cli",
                    "args": ["--acp"],
                    "env": { "FOO": "bar" },
                    "icon": "spark"
                }
            ]"#,
        )
        .unwrap();
        let loaded = load_from_data_dir(dir.path()).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "my-acp");
        assert_eq!(loaded[0].env.get("FOO").map(String::as_str), Some("bar"));

        // Wrapped object format is also accepted.
        std::fs::write(
            &path,
            r#"{"harnesses":[{"id":"second","label":"Second","command":"sec"}]}"#,
        )
        .unwrap();
        let loaded = load_from_data_dir(dir.path()).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "second");
        assert!(loaded[0].args.is_empty());
        assert_eq!(loaded[0].icon, None);

        // Duplicate ids fail explicitly.
        std::fs::write(
            &path,
            r#"[
                {"id":"dup","label":"One","command":"one"},
                {"id":"dup","label":"Two","command":"two"}
            ]"#,
        )
        .unwrap();
        assert!(matches!(
            load_from_data_dir(dir.path()).unwrap_err(),
            ConfigError::DuplicateId(ref id) if id == "dup"
        ));

        // Reserved id inside file fails explicitly.
        std::fs::write(
            &path,
            r#"[{"id":"claude","label":"Impostor","command":"fake"}]"#,
        )
        .unwrap();
        assert!(matches!(
            load_from_data_dir(dir.path()).unwrap_err(),
            ConfigError::ReservedId(ref id) if id == "claude"
        ));

        // Oversized file trips TooLarge before JSON parsing.
        let giant = vec![b' '; (MAX_CONFIG_BYTES + 16) as usize];
        std::fs::write(&path, giant).unwrap();
        assert!(matches!(
            load_from_data_dir(dir.path()).unwrap_err(),
            ConfigError::TooLarge { .. }
        ));
    }

    #[test]
    fn resolve_command_respects_overrides_and_refuses_relative_paths() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            resolve_command("nonexistent-cli-xyz", Some(&exe)),
            Resolution::Executable(exe.clone())
        );
        let missing = std::env::temp_dir().join("or-acp-does-not-exist-xyz");
        // An explicit override that does not exist never falls back to PATH.
        assert_eq!(
            resolve_command(&exe.to_string_lossy(), Some(&missing)),
            Resolution::Unavailable
        );
        assert_eq!(
            resolve_command(&exe.to_string_lossy(), None),
            Resolution::Executable(exe)
        );
        assert_eq!(
            resolve_command("./relative-agent", None),
            Resolution::Unavailable
        );
    }
}
