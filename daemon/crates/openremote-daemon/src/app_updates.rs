//! Upstream version checks and one-click CLI updates for built-in Apps.
//!
//! Each built-in App (`claude`, `codex`, `grok`, `pi`, `opencode`, `agy`,
//! `kilo`, `muse`, `freehand`) publishes its stable release metadata at the same
//! upstream endpoint its own installer reads. Checking never mutates user
//! config or credentials, and running an update invokes the App's own update
//! command detached with stdin closed (plus a Windows release-zip fallback
//! when OpenCode or Kilo Code was installed into `~\\.opencode\\bin` or
//! `~\\.kilo\\bin`).

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use futures_util::future::join_all;
use openremote_core::{Harness, now_ms};
use openremote_harness::Resolution;
use openremote_harness::paths::{home_dir, under};
use serde_json::Value;

use crate::freehand::FreehandTarget;
use crate::install::{self, Arch, InstallOptions, Os};

pub const AUTO_CHECK_TTL_MS: i64 = 2 * 60 * 60 * 1000;

const BUILTIN_IDS: &[&str] = &[
    "claude", "codex", "grok", "pi", "opencode", "agy", "kilo", "muse", "freehand",
];

#[derive(Default)]
pub struct AppUpdateCache {
    pub latest: HashMap<String, String>,
    pub checked_at_ms: Option<i64>,
    pub checking: bool,
}

impl AppUpdateCache {
    pub fn is_fresh(&self, now: i64) -> bool {
        self.checked_at_ms
            .is_some_and(|at| now.saturating_sub(at) < AUTO_CHECK_TTL_MS)
    }

    pub fn apply_to_harness(&self, h: &mut Harness, updating: bool, is_windows: bool) {
        let updates_itself = h
            .path
            .as_deref()
            .is_some_and(|path| openremote_codex::from_desktop_app(Path::new(path)));
        if !h.available || h.plugin.is_some() || !is_builtin(&h.id) || updates_itself {
            h.latest_version = None;
            h.update_available = false;
            h.updating = false;
            h.update_command = None;
            return;
        }
        let latest = self.latest.get(&h.id).cloned();
        let update_available = match (h.version.as_deref(), latest.as_deref()) {
            (Some(installed), Some(upstream)) => is_newer_version(installed, upstream),
            _ => false,
        };
        h.latest_version = latest;
        h.update_available = update_available;
        h.updating = updating;
        h.update_command = update_command_display(&h.id, is_windows).map(String::from);
    }
}

pub fn is_builtin(harness_id: &str) -> bool {
    BUILTIN_IDS.contains(&harness_id)
}

#[derive(Clone, Debug)]
pub enum UpdateTarget {
    Resolution(Resolution),
    Freehand(FreehandTarget),
}

pub fn update_command_display(harness_id: &str, is_windows: bool) -> Option<&'static str> {
    match harness_id {
        "claude" => Some("claude update"),
        "codex" => Some("codex update"),
        "grok" => Some("grok update"),
        "pi" => Some("pi update --self"),
        "opencode" => Some("opencode upgrade"),
        "agy" => Some("agy update"),
        "kilo" => Some("kilo upgrade"),
        // Muse has no update command: its launcher updates what it starts.
        "muse" => Some(if is_windows {
            "irm https://dev.meta.ai/install.ps1 | iex"
        } else {
            "curl -fsSL https://dev.meta.ai/install.sh | bash"
        }),
        "freehand" => Some(if is_windows {
            "wsl.exe -- freehand update"
        } else {
            "freehand update"
        }),
        _ => None,
    }
}

/// Parse a strict `MAJOR.MINOR.PATCH` stable version string, tolerating an
/// optional `rust-v` or `v` prefix and rejecting pre-release or build suffixes.
pub fn parse_stable_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }
    let stripped = trimmed
        .strip_prefix("rust-v")
        .or_else(|| trimmed.strip_prefix('v'))
        .unwrap_or(trimmed);
    let parsed = semver::Version::parse(stripped).ok()?;
    if !parsed.pre.is_empty() || !parsed.build.is_empty() {
        return None;
    }
    Some(parsed.to_string())
}

/// Extract `__version__ = "X.Y.Z"` from Freehand's `src/freehand/__init__.py`.
pub fn parse_freehand_init_version(source: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("__version__") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let value = rest.trim();
        let inner = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')));
        if let Some(version) = inner.and_then(parse_stable_version) {
            return Some(version);
        }
    }
    None
}

/// Returns `true` when `latest` is a valid stable semver strictly newer than
/// `installed`.
pub fn is_newer_version(installed: &str, latest: &str) -> bool {
    let Some(installed_norm) = parse_stable_version(installed) else {
        return false;
    };
    let Some(latest_norm) = parse_stable_version(latest) else {
        return false;
    };
    let (Ok(cur), Ok(up)) = (
        semver::Version::parse(&installed_norm),
        semver::Version::parse(&latest_norm),
    ) else {
        return false;
    };
    up > cur
}

/// Pure parser for each App's upstream metadata payload, tested offline.
pub fn extract_latest_for(harness_id: &str, body: &str) -> Option<String> {
    match harness_id {
        "claude" | "grok" => parse_stable_version(body),
        "freehand" => parse_freehand_init_version(body),
        "codex" => {
            let v: Value = serde_json::from_str(body).ok()?;
            v.get("tag_name")
                .and_then(Value::as_str)
                .and_then(parse_stable_version)
        }
        "pi" => {
            let v: Value = serde_json::from_str(body).ok()?;
            v.get("version")
                .or_else(|| v.get("latest"))
                .and_then(Value::as_str)
                .and_then(parse_stable_version)
        }
        "opencode" => {
            let v: Value = serde_json::from_str(body).ok()?;
            v.get("version")
                .or_else(|| v.get("tag_name"))
                .and_then(Value::as_str)
                .and_then(parse_stable_version)
        }
        "agy" => {
            let v: Value = serde_json::from_str(body).ok()?;
            v.get("version")
                .and_then(Value::as_str)
                .and_then(parse_stable_version)
        }
        // `1.5.5-R11585.1`: the part after the dash counts Meta's builds, and
        // is no pre-release.
        "muse" => {
            let v: Value = serde_json::from_str(body).ok()?;
            let (version, _build) = v.get("version")?.as_str()?.split_once("-R")?;
            parse_stable_version(version)
        }
        "kilo" => {
            let v: Value = serde_json::from_str(body).ok()?;
            v.get("latest")
                .and_then(Value::as_str)
                .and_then(parse_stable_version)
        }
        _ => None,
    }
}

fn agy_platform_key(os: Os, arch: Arch) -> &'static str {
    match (os, arch) {
        (Os::Windows, Arch::X64) => "windows_amd64",
        (Os::Windows, Arch::Arm64) => "windows_arm64",
        (Os::Macos, Arch::X64) => "darwin_amd64",
        (Os::Macos, Arch::Arm64) => "darwin_arm64",
        (Os::Linux, Arch::X64) => "linux_amd64",
        (Os::Linux, Arch::Arm64) => "linux_arm64",
    }
}

fn candidate_urls(harness_id: &str) -> Vec<String> {
    match harness_id {
        "claude" => vec!["https://downloads.claude.ai/claude-code-releases/latest".to_string()],
        "codex" => vec![
            "https://releases.openai.com/codex/channels/latest".to_string(),
            "https://api.github.com/repos/openai/codex/releases/latest".to_string(),
        ],
        "grok" => vec![
            "https://x.ai/cli/stable".to_string(),
            "https://storage.googleapis.com/grok-build-public-artifacts/cli/stable".to_string(),
        ],
        "pi" => vec![
            "https://pi.dev/api/installer/releases/latest".to_string(),
            "https://registry.npmjs.org/-/package/%40earendil-works%2Fpi-coding-agent/dist-tags"
                .to_string(),
        ],
        "opencode" => vec![
            "https://opencode.ai/update/api/latest/cli/npm".to_string(),
            "https://api.github.com/repos/anomalyco/opencode/releases/latest".to_string(),
        ],
        "agy" => {
            let Some(arch) = install::this_arch() else {
                return Vec::new();
            };
            let platform = agy_platform_key(install::this_os(), arch);
            vec![format!(
                "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{platform}.json"
            )]
        }
        "kilo" => {
            vec!["https://registry.npmjs.org/-/package/%40kilocode%2Fcli/dist-tags".to_string()]
        }
        "muse" => vec!["https://api.meta.ai/muse-code/channels/muse-stable".to_string()],
        "freehand" => vec![
            "https://raw.githubusercontent.com/microsoft/FreeHand/main/src/freehand/__init__.py"
                .to_string(),
        ],
        _ => Vec::new(),
    }
}

async fn fetch_one_latest(client: &reqwest::Client, harness_id: &str) -> Option<String> {
    for url in candidate_urls(harness_id) {
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(body) = resp.text().await else {
            continue;
        };
        if let Some(version) = extract_latest_for(harness_id, &body) {
            return Some(version);
        }
    }
    None
}

/// Query upstream release metadata in parallel for the requested built-in App IDs.
pub async fn fetch_latest_versions(harness_ids: &[String]) -> HashMap<String, String> {
    if std::env::var("OPENREMOTE_SKIP_APP_UPDATE_CHECKS").as_deref() == Ok("1") {
        return HashMap::new();
    }
    let targets: Vec<&String> = harness_ids.iter().filter(|id| is_builtin(id)).collect();
    if targets.is_empty() {
        return HashMap::new();
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent("openremote-daemon")
        .build()
    else {
        return HashMap::new();
    };
    let fetches = targets
        .into_iter()
        .map(|id| {
            let client = client.clone();
            let id = id.clone();
            async move {
                let version = fetch_one_latest(&client, &id).await;
                (id, version)
            }
        })
        .collect::<Vec<_>>();
    let mut results = HashMap::new();
    for (id, version) in join_all(fetches).await {
        if let Some(v) = version {
            results.insert(id, v);
        }
    }
    results
}

fn update_args(harness_id: &str) -> Option<&'static [&'static str]> {
    match harness_id {
        "claude" | "codex" | "grok" | "agy" | "freehand" => Some(&["update"]),
        "pi" => Some(&["update", "--self"]),
        "opencode" | "kilo" => Some(&["upgrade"]),
        _ => None,
    }
}

fn command_for_resolution(
    resolution: &Resolution,
    args: &[&str],
) -> Result<tokio::process::Command, String> {
    let mut cmd = match resolution {
        Resolution::Executable(path) => tokio::process::Command::new(path),
        Resolution::NodeScript { node, script } => {
            let mut cmd = tokio::process::Command::new(node);
            cmd.arg(script);
            cmd
        }
        Resolution::Unavailable => return Err("App executable is not available".to_string()),
    };
    cmd.args(args);
    Ok(cmd)
}

/// Muse's launcher, told to fetch the newest version and stop. It cannot ask
/// for a login here, so a download that needs one fails and says so.
fn muse_update_command(target: &UpdateTarget) -> Result<tokio::process::Command, String> {
    let UpdateTarget::Resolution(Resolution::Executable(program)) = target else {
        return Err("App executable is not available".into());
    };
    let launcher = openremote_muse::resolve::launcher(program).ok_or(
        "This Muse Code did not come from Meta's installer. Update it the way it was installed.",
    )?;
    let mut cmd = if cfg!(windows) {
        let mut cmd = tokio::process::Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(launcher);
        cmd
    } else {
        tokio::process::Command::new(launcher)
    };
    cmd.env("MUSE_LAUNCHER_INSTALL", "1").env("MUSE_LOGIN", "0");
    Ok(cmd)
}

fn comes_with_desktop_app(target: &UpdateTarget) -> bool {
    matches!(target, UpdateTarget::Resolution(Resolution::Executable(path))
        if openremote_codex::from_desktop_app(path))
}

fn is_standalone_windows_bin(harness_id: &str, target: &UpdateTarget) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Some(home) = home_dir() else {
        return false;
    };
    let expected = match harness_id {
        "opencode" => under(&home, &[".opencode", "bin", "opencode.exe"]),
        "kilo" => under(&home, &[".kilo", "bin", "kilo.exe"]),
        _ => return false,
    };
    let UpdateTarget::Resolution(Resolution::Executable(path)) = target else {
        return false;
    };
    paths_match(path, &expected)
}

fn paths_match(left: &Path, right: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('/', "\\");
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
        if cfg!(windows) {
            s.to_ascii_lowercase()
        } else {
            s
        }
    };
    norm(left) == norm(right)
}

/// Run the native update command for an installed App, honoring an optional
/// `OPENREMOTE_UPDATE_CMD` override (for integration tests).
pub async fn run_update(harness_id: &str, target: &UpdateTarget) -> Result<String, String> {
    let custom = std::env::var("OPENREMOTE_UPDATE_CMD").ok();
    run_update_with(harness_id, target, custom.as_deref()).await
}

pub async fn run_update_with(
    harness_id: &str,
    target: &UpdateTarget,
    command: Option<&str>,
) -> Result<String, String> {
    let mut cmd = if let Some(command) = command {
        let mut parts = command.split_whitespace();
        let program = parts.next().ok_or("empty update command")?;
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(parts);
        cmd
    } else if harness_id == "muse" {
        muse_update_command(target)?
    } else if comes_with_desktop_app(target) {
        return Err(
            "This Codex is part of the ChatGPT desktop app. Update that app instead.".into(),
        );
    } else {
        let args = update_args(harness_id)
            .ok_or_else(|| format!("'{harness_id}' does not support automatic updates"))?;
        match target {
            UpdateTarget::Resolution(res) => command_for_resolution(res, args)?,
            UpdateTarget::Freehand(fh) => {
                let owned_args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
                fh.command(&owned_args).map_err(|e| e.to_string())?
            }
        }
    };

    if harness_id == "pi" {
        if let Some(bin) = install::pi_node_bin() {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut dirs = vec![bin];
            dirs.extend(std::env::split_paths(&path));
            if let Ok(joined) = std::env::join_paths(dirs) {
                cmd.env("PATH", joined);
            }
        }
    }

    install::detach(&mut cmd);
    let run = cmd.stdin(Stdio::null()).kill_on_drop(true).output();
    let result = match tokio::time::timeout(Duration::from_secs(600), run).await {
        Ok(output) => install::finish(output),
        Err(_) => Err("the updater timed out after ten minutes".to_string()),
    };

    if result.is_err() && command.is_none() && is_standalone_windows_bin(harness_id, target) {
        return install::install(harness_id, InstallOptions::default()).await;
    }

    result
}

/// Current unix timestamp in milliseconds, re-exported for Supervisor cache stamping.
pub fn checked_now_ms() -> i64 {
    now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_version_parses_prefixes_and_rejects_prereleases() {
        assert_eq!(parse_stable_version("2.1.346\n"), Some("2.1.346".into()));
        assert_eq!(
            parse_stable_version("rust-v0.177.4"),
            Some("0.177.4".into())
        );
        assert_eq!(parse_stable_version("v2.5.1"), Some("2.5.1".into()));
        assert_eq!(parse_stable_version("0.1.5"), Some("0.1.5".into()));

        assert_eq!(parse_stable_version("0.178.0-alpha.1"), None);
        assert_eq!(parse_stable_version("0.0.0-beta-17236"), None);
        assert_eq!(parse_stable_version("7.8.44-rc.1"), None);
        assert_eq!(parse_stable_version("<html>not found</html>"), None);
        assert_eq!(parse_stable_version(""), None);
    }

    #[test]
    fn freehand_init_version_parses_single_or_double_quotes() {
        let src = "\"\"\"Freehand.\"\"\"\n\n__version__ = \"0.1.5\"\n";
        assert_eq!(parse_freehand_init_version(src), Some("0.1.5".into()));
        assert_eq!(
            parse_freehand_init_version("__version__ = '0.2.0'\n"),
            Some("0.2.0".into())
        );
        assert_eq!(
            parse_freehand_init_version("__version__ = \"0.2.0-rc1\"\n"),
            None
        );
    }

    #[test]
    fn semver_comparison_identifies_strictly_newer_versions() {
        assert!(is_newer_version("0.167.0", "0.177.4"));
        assert!(is_newer_version("1.4.0", "1.10.0"));
        assert!(is_newer_version("2.1.336", "2.1.346"));
        assert!(!is_newer_version("2.5.1", "2.5.1"));
        assert!(!is_newer_version("2.5.2", "2.5.1"));
        assert!(!is_newer_version("2.5.1", "2.6.0-beta.1"));
        assert!(!is_newer_version("bad", "1.0.0"));
    }

    #[test]
    fn extract_latest_for_handles_every_app() {
        assert_eq!(
            extract_latest_for("claude", "2.1.346\n"),
            Some("2.1.346".into())
        );
        assert_eq!(
            extract_latest_for("codex", r#"{"tag_name":"rust-v0.177.4","assets":[]}"#),
            Some("0.177.4".into())
        );
        assert_eq!(
            extract_latest_for("grok", "1.0.112\n"),
            Some("1.0.112".into())
        );
        assert_eq!(
            extract_latest_for("pi", r#"{"version":"1.10.0"}"#),
            Some("1.10.0".into())
        );
        assert_eq!(
            extract_latest_for("pi", r#"{"latest":"1.10.0","legacy-node20":"0.74.2"}"#),
            Some("1.10.0".into())
        );
        assert_eq!(
            extract_latest_for("opencode", r#"{"channel":"latest","version":"2.5.1"}"#),
            Some("2.5.1".into())
        );
        assert_eq!(
            extract_latest_for("opencode", r#"{"tag_name":"v2.5.1"}"#),
            Some("2.5.1".into())
        );
        assert_eq!(
            extract_latest_for("agy", r#"{"version":"1.5.30","url":"https://x.test"}"#),
            Some("1.5.30".into())
        );
        assert_eq!(
            extract_latest_for("kilo", r#"{"latest":"7.8.40","rc":"7.8.44"}"#),
            Some("7.8.40".into())
        );
        assert_eq!(
            extract_latest_for("freehand", "__version__ = \"0.1.5\"\n"),
            Some("0.1.5".into())
        );
        let muse = extract_latest_for("muse", r#"{"version":"1.5.5-R11585.1"}"#).unwrap();
        assert_eq!(muse, "1.5.5");
        assert!(is_newer_version("1.5.4", &muse) && !is_newer_version("1.5.5", &muse));
        assert_eq!(extract_latest_for("unknown", "1.0.0"), None);
    }

    #[test]
    fn cache_enrichment_sets_update_fields_only_for_available_builtins() {
        let mut cache = AppUpdateCache::default();
        cache.latest.insert("codex".into(), "0.177.4".into());
        cache.latest.insert("opencode".into(), "2.5.1".into());

        let mut codex = Harness {
            id: "codex".into(),
            name: "Codex".into(),
            plugin: None,
            problem: None,
            path: Some("/usr/bin/codex".into()),
            version: Some("0.167.0".into()),
            available: true,
            enabled: true,
            fast_supported: true,
            prompt_suggestions: None,
            honors: Default::default(),
            signed_in: Some(true),
            app_accounts_supported: true,
            app_accounts: None,
            codex_installs: None,
            using_api_key: false,
            default_model: None,
            default_effort: None,
            custom_endpoint_supported: false,
            permission_modes: Vec::new(),
            default_permission: None,
            models_captured_at: None,
            settings_live: false,
            latest_version: None,
            update_available: false,
            updating: false,
            update_command: None,
            icon_data_url: None,
        };
        cache.apply_to_harness(&mut codex, false, false);
        assert_eq!(codex.latest_version.as_deref(), Some("0.177.4"));
        assert!(codex.update_available);
        assert!(!codex.updating);
        assert_eq!(codex.update_command.as_deref(), Some("codex update"));

        let mut desktop = codex.clone();
        desktop.path =
            Some(r"C:\Users\x\AppData\Local\OpenAI\Codex\bin\c38161ad8494f88c\codex.exe".into());
        cache.apply_to_harness(&mut desktop, false, true);
        assert!(!desktop.update_available);
        assert_eq!(desktop.update_command, None);

        let mut opencode = codex.clone();
        opencode.id = "opencode".into();
        opencode.version = Some("2.5.1".into());
        cache.apply_to_harness(&mut opencode, true, true);
        assert_eq!(opencode.latest_version.as_deref(), Some("2.5.1"));
        assert!(!opencode.update_available);
        assert!(opencode.updating);
        assert_eq!(opencode.update_command.as_deref(), Some("opencode upgrade"));

        let mut plugin = codex.clone();
        plugin.id = "freebuff".into();
        plugin.plugin = Some("freebuff@openremote".into());
        cache.apply_to_harness(&mut plugin, false, false);
        assert_eq!(plugin.latest_version, None);
        assert!(!plugin.update_available);
        assert_eq!(plugin.update_command, None);
    }

    #[test]
    fn display_commands_cover_all_builtins_including_wsl_freehand() {
        assert_eq!(
            update_command_display("claude", false),
            Some("claude update")
        );
        assert_eq!(
            update_command_display("freehand", false),
            Some("freehand update")
        );
        assert_eq!(
            update_command_display("freehand", true),
            Some("wsl.exe -- freehand update")
        );
        assert_eq!(update_command_display("custom-acp", false), None);
    }

    #[tokio::test]
    async fn run_update_with_executes_command_and_reports_errors() {
        let target = UpdateTarget::Resolution(Resolution::Unavailable);
        let ok_cmd = if cfg!(windows) {
            "cmd /c echo updated-ok"
        } else {
            "echo updated-ok"
        };
        let out = run_update_with("codex", &target, Some(ok_cmd))
            .await
            .expect("mock update should succeed");
        assert!(out.contains("updated-ok"));

        let fail_cmd = if cfg!(windows) {
            "cmd /c exit 1"
        } else {
            "false"
        };
        assert!(
            run_update_with("codex", &target, Some(fail_cmd))
                .await
                .is_err()
        );
    }
}
