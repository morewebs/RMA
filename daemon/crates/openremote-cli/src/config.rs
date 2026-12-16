//! Daemon connection discovery, environment lookup, dynamic `mcp-port` reload,
//! and on-demand standalone daemon startup (`openremote-daemon serve`).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// File in `<data_dir>` where `openremote-daemon` publishes its loopback port.
pub const PORT_FILE: &str = "mcp-port";

/// File in `<data_dir>` where `openremote-daemon` stores its bearer token.
pub const TOKEN_FILE: &str = "token";

/// File in `<data_dir>` where `openremote-daemon` publishes PID/mode metadata.
pub const INSTANCE_FILE: &str = "daemon.json";

/// Primary (`RMA_*`) and legacy (`OPENREMOTE_*`) environment variable names.
pub const ENV_RMA_API_URL: &str = "RMA_API_URL";
pub const ENV_API_URL: &str = "OPENREMOTE_API_URL";
pub const ENV_RMA_TOKEN: &str = "RMA_TOKEN";
pub const ENV_TOKEN: &str = "OPENREMOTE_TOKEN";
pub const ENV_RMA_DATA_DIR: &str = "RMA_DATA_DIR";
pub const ENV_DATA_DIR: &str = "OPENREMOTE_DATA_DIR";
pub const ENV_RMA_CHAT_ID: &str = "RMA_CHAT_ID";
pub const ENV_CHAT_ID: &str = "OPENREMOTE_CHAT_ID";
/// How deep in a team a chat is. The daemon sets it in a chat's own
/// processes, so it also tells a chat's shell from a person's terminal.
pub const ENV_TEAM_DEPTH: &str = "RMA_TEAM_DEPTH";
pub const ENV_RMA_DEVICE: &str = "RMA_DEVICE";
pub const ENV_DEVICE: &str = "OPENREMOTE_DEVICE";
pub const ENV_RMA_DAEMON_BIN: &str = "RMA_DAEMON_BIN";
pub const ENV_DAEMON_BIN: &str = "OPENREMOTE_DAEMON_BIN";
pub const ENV_NO_AUTOSTART: &str = "RMA_NO_AUTOSTART";

const AUTOSTART_TIMEOUT: Duration = Duration::from_secs(20);
const AUTOSTART_POLL: Duration = Duration::from_millis(120);

/// Metadata recorded in `<data_dir>/daemon.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonInstanceInfo {
    pub pid: u32,
    pub mode: String,
    pub port: u16,
    pub started_at_ms: i64,
    pub version: String,
}

/// Outcome of ensuring a local daemon is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonStartOutcome {
    AlreadyRunning,
    Started,
}

/// Failures when discovering, validating, or auto-starting the daemon.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("invalid daemon URL '{url}': {reason}")]
    InvalidUrl { url: String, reason: String },
    #[error(
        "could not determine daemon URL: start RMA, run `rma-cli daemon start`, or set {ENV_RMA_API_URL} (checked {})",
        port_file.display()
    )]
    MissingUrl { port_file: PathBuf },
    #[error(
        "could not read daemon token: set {ENV_RMA_TOKEN} or ensure {} is readable",
        token_file.display()
    )]
    MissingToken { token_file: PathBuf },
    #[error(
        "could not locate `openremote-daemon` binary to auto-start RMA: install RMA or set {ENV_RMA_DAEMON_BIN}"
    )]
    DaemonBinaryNotFound,
    #[error("failed to start `openremote-daemon serve`: {0}")]
    DaemonStartFailed(String),
}

/// Abstract environment lookup so unit tests never mutate process-global env.
#[derive(Clone, Debug)]
pub enum EnvLookup {
    System,
    Map(HashMap<String, String>),
}

impl EnvLookup {
    pub fn system() -> Self {
        Self::System
    }

    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Self::Map(
            pairs
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<String> {
        match self {
            Self::System => std::env::var(key).ok(),
            Self::Map(map) => map.get(key).cloned(),
        }
    }

    /// Return the first non-empty trimmed value across candidate env vars.
    pub fn get_first(&self, keys: &[&str]) -> Option<String> {
        for key in keys {
            if let Some(val) = self.get(key) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    }

    /// Whether auto-starting a local daemon is disabled via `RMA_NO_AUTOSTART`.
    pub fn autostart_disabled(&self) -> bool {
        self.get(ENV_NO_AUTOSTART).is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
    }

    /// Resolve the RMA / OpenRemote data directory (`RMA_DATA_DIR`,
    /// `OPENREMOTE_DATA_DIR`, or `~/.openremote`).
    pub fn default_data_dir(&self) -> PathBuf {
        if let Some(dir) = self.get_first(&[ENV_RMA_DATA_DIR, ENV_DATA_DIR]) {
            return PathBuf::from(dir);
        }
        let home = self
            .get("USERPROFILE")
            .or_else(|| self.get("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".openremote")
    }
}

/// Resolved daemon endpoint and optional bearer token.
///
/// `Debug` redacts the bearer token so diagnostics can never echo credentials.
#[derive(Clone)]
pub struct CliConfig {
    pub base_url: String,
    pub host: String,
    pub port: u16,
    pub base_path: String,
    token: Option<String>,
    pub data_dir: PathBuf,
    /// True when URL came from `<data_dir>/mcp-port` (eligible for live reload
    /// on daemon restart / desktop GUI handoff).
    pub url_from_port_file: bool,
    /// True when token came from `<data_dir>/token` (eligible for reload).
    pub token_from_file: bool,
    /// True when CLI/MCP may auto-start `openremote-daemon serve` on disconnect.
    pub autostart: bool,
}

impl fmt::Debug for CliConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CliConfig")
            .field("base_url", &self.base_url)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("base_path", &self.base_path)
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .field("data_dir", &self.data_dir)
            .field("url_from_port_file", &self.url_from_port_file)
            .field("autostart", &self.autostart)
            .finish()
    }
}

/// Options controlling how [`CliConfig`] resolves and connects.
#[derive(Clone, Debug, Default)]
pub struct ResolveOptions<'a> {
    pub url: Option<&'a str>,
    pub token: Option<&'a str>,
    pub data_dir: Option<&'a Path>,
    pub require_token: bool,
    pub autostart: bool,
}

impl CliConfig {
    /// Resolve connection parameters from CLI overrides, environment variables
    /// (`RMA_*` then `OPENREMOTE_*`), and local `<data_dir>` files.
    pub fn resolve(
        url_override: Option<&str>,
        token_override: Option<&str>,
        data_dir_override: Option<&Path>,
        env: &EnvLookup,
        require_token: bool,
    ) -> Result<Self, ConfigError> {
        Self::resolve_with(
            ResolveOptions {
                url: url_override,
                token: token_override,
                data_dir: data_dir_override,
                require_token,
                autostart: false,
            },
            env,
        )
    }

    /// Resolve connection parameters with explicit autostart configuration.
    pub fn resolve_with(opts: ResolveOptions<'_>, env: &EnvLookup) -> Result<Self, ConfigError> {
        let data_dir = opts
            .data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| env.default_data_dir());

        let explicit_url = opts
            .url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| env.get_first(&[ENV_RMA_API_URL, ENV_API_URL]));

        let (raw_url, url_from_port_file) = match explicit_url {
            Some(url) => (url, false),
            None => match read_port_url(&data_dir) {
                Some(url) => (url, true),
                None => {
                    return Err(ConfigError::MissingUrl {
                        port_file: data_dir.join(PORT_FILE),
                    });
                }
            },
        };

        let parsed = parse_http_base_url(&raw_url)?;

        let explicit_token = opts
            .token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| env.get_first(&[ENV_RMA_TOKEN, ENV_TOKEN]));

        let (token, token_from_file) = match explicit_token {
            Some(tok) => (Some(tok), false),
            None => (read_token_file(&data_dir), true),
        };

        if opts.require_token && token.is_none() {
            return Err(ConfigError::MissingToken {
                token_file: data_dir.join(TOKEN_FILE),
            });
        }

        if let Some(ref tok) = token {
            if tok.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
                return Err(ConfigError::InvalidUrl {
                    url: parsed.base_url,
                    reason: "bearer token contains control characters".to_string(),
                });
            }
        }

        let autostart = opts.autostart && url_from_port_file && !env.autostart_disabled();

        Ok(Self {
            base_url: parsed.base_url,
            host: parsed.host,
            port: parsed.port,
            base_path: parsed.base_path,
            token,
            data_dir,
            url_from_port_file,
            token_from_file,
            autostart,
        })
    }

    /// Resolve connection parameters, automatically starting a standalone local
    /// `openremote-daemon serve` when no daemon is currently listening and
    /// `opts.autostart` is enabled (and no explicit `--url` / `RMA_API_URL` was set).
    pub async fn resolve_or_autostart(
        opts: ResolveOptions<'_>,
        env: &EnvLookup,
    ) -> Result<(Self, DaemonStartOutcome), ConfigError> {
        let data_dir = opts
            .data_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| env.default_data_dir());
        let has_explicit_url = opts.url.map(str::trim).is_some_and(|s| !s.is_empty())
            || env.get_first(&[ENV_RMA_API_URL, ENV_API_URL]).is_some();
        let can_autostart = opts.autostart && !has_explicit_url && !env.autostart_disabled();

        match Self::resolve_with(opts.clone(), env) {
            Ok(cfg) => {
                if !can_autostart || probe_healthz(&cfg.host, cfg.port, &cfg.base_path).await {
                    return Ok((cfg, DaemonStartOutcome::AlreadyRunning));
                }
                // Port file exists but points at a stale/dead daemon: auto-start a fresh one.
                let fresh = start_local_daemon(&data_dir, env).await?;
                let mut resolved = Self::resolve_with(opts, env)?;
                if resolved.port != fresh {
                    resolved.port = fresh;
                    resolved.base_url = format!("http://127.0.0.1:{fresh}");
                }
                Ok((resolved, DaemonStartOutcome::Started))
            }
            Err(ConfigError::MissingUrl { .. } | ConfigError::MissingToken { .. })
                if can_autostart =>
            {
                let fresh = start_local_daemon(&data_dir, env).await?;
                let mut resolved = Self::resolve_with(opts, env)?;
                if resolved.port != fresh {
                    resolved.port = fresh;
                    resolved.base_url = format!("http://127.0.0.1:{fresh}");
                }
                Ok((resolved, DaemonStartOutcome::Started))
            }
            Err(err) => Err(err),
        }
    }

    /// Re-read `<data_dir>/mcp-port` and `<data_dir>/token` when discovered from
    /// files. Returns `true` if the endpoint or token changed (for example after
    /// a daemon restart or desktop GUI handoff).
    pub fn reload_from_data_dir(&mut self) -> bool {
        let mut changed = false;
        if self.url_from_port_file {
            if let Some(raw_url) = read_port_url(&self.data_dir) {
                if let Ok(parsed) = parse_http_base_url(&raw_url) {
                    if parsed.port != self.port || parsed.base_url != self.base_url {
                        self.base_url = parsed.base_url;
                        self.host = parsed.host;
                        self.port = parsed.port;
                        self.base_path = parsed.base_path;
                        changed = true;
                    }
                }
            }
        }
        if self.token_from_file {
            if let Some(tok) = read_token_file(&self.data_dir) {
                if !tok.chars().any(|c| matches!(c, '\r' | '\n' | '\0'))
                    && self.token.as_deref() != Some(tok.as_str())
                {
                    self.token = Some(tok);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Bearer token for `Authorization` headers, if available.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

/// Read `<data_dir>/daemon.json` if present and valid.
pub fn read_instance_info(data_dir: &Path) -> Option<DaemonInstanceInfo> {
    let bytes = std::fs::read(data_dir.join(INSTANCE_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Locate the `openremote-daemon` executable for on-demand local startup.
///
/// Search order:
/// 1. `RMA_DAEMON_BIN` / `OPENREMOTE_DAEMON_BIN`
/// 2. Sibling binary beside the current executable (`rma-cli` / `rma-mcp`)
/// 3. Portable npm cache (`%LOCALAPPDATA%/moreweb/openremote/<tag>/openremote-daemon.exe`)
/// 4. `PATH` lookup
pub fn discover_daemon_binary(env: &EnvLookup) -> Option<PathBuf> {
    if let Some(explicit) = env.get_first(&[ENV_RMA_DAEMON_BIN, ENV_DAEMON_BIN]) {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }

    let bin_name = if cfg!(windows) {
        "openremote-daemon.exe"
    } else {
        "openremote-daemon"
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }

    // Check @morewebs/rma portable cache on Windows.
    if cfg!(windows) {
        if let Some(base) = env.get_first(&["LOCALAPPDATA", "APPDATA"]) {
            let root = PathBuf::from(base).join("moreweb").join("openremote");
            if let Ok(raw) = std::fs::read_to_string(root.join("current.json")) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(tag) = val.get("tag").and_then(|v| v.as_str()) {
                        let cached = root.join(tag).join(bin_name);
                        if cached.is_file() {
                            return Some(cached);
                        }
                    }
                }
            }
        }
    }

    // Check PATH.
    if let Some(path_var) = env.get("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Spawn `openremote-daemon serve` completely detached with null stdio (so it
/// never leaks `READY ...` or holds open an MCP client's stdout pipe) and wait
/// until it answers `GET /healthz` on its published `mcp-port`.
pub async fn start_local_daemon(data_dir: &Path, env: &EnvLookup) -> Result<u16, ConfigError> {
    // Fast path: already healthy.
    if let Some(port) = read_port_number(data_dir) {
        if probe_healthz("127.0.0.1", port, "").await {
            return Ok(port);
        }
    }

    let bin = discover_daemon_binary(env).ok_or(ConfigError::DaemonBinaryNotFound)?;
    std::fs::create_dir_all(data_dir).map_err(|err| {
        ConfigError::DaemonStartFailed(format!(
            "could not create data dir {}: {err}",
            data_dir.display()
        ))
    })?;

    let mut cmd = std::process::Command::new(&bin);
    cmd.arg("serve")
        .env(ENV_DATA_DIR, data_dir)
        .env(ENV_RMA_DATA_DIR, data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }

    let mut child = cmd.spawn().map_err(|err| {
        ConfigError::DaemonStartFailed(format!("failed spawning {}: {err}", bin.display()))
    })?;

    let deadline = tokio::time::Instant::now() + AUTOSTART_TIMEOUT;
    loop {
        if let Some(port) = read_port_number(data_dir) {
            if read_token_file(data_dir).is_some() && probe_healthz("127.0.0.1", port, "").await {
                return Ok(port);
            }
        }
        // If our child exited early, another concurrent starter might have won the race.
        if let Ok(Some(status)) = child.try_wait() {
            if let Some(port) = read_port_number(data_dir) {
                if probe_healthz("127.0.0.1", port, "").await {
                    return Ok(port);
                }
            }
            return Err(ConfigError::DaemonStartFailed(format!(
                "`openremote-daemon serve` exited prematurely with {status}"
            )));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ConfigError::DaemonStartFailed(format!(
                "timed out after {}s waiting for daemon health on {}",
                AUTOSTART_TIMEOUT.as_secs(),
                data_dir.join(PORT_FILE).display()
            )));
        }
        tokio::time::sleep(AUTOSTART_POLL).await;
    }
}

/// Quick loopback probe of `GET /healthz` with a short timeout.
pub async fn probe_healthz(host: &str, port: u16, base_path: &str) -> bool {
    let addr = format!("{host}:{port}");
    let stream = match tokio::time::timeout(
        Duration::from_millis(500),
        tokio::net::TcpStream::connect(&addr),
    )
    .await
    {
        Ok(Ok(stream)) => stream,
        _ => return false,
    };
    let io = hyper_util::rt::TokioIo::new(stream);
    let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(io).await else {
        return false;
    };
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let target = if base_path.is_empty() {
        "/healthz".to_string()
    } else {
        format!("{base_path}/healthz")
    };
    let Ok(req) = http::Request::builder()
        .method(http::Method::GET)
        .uri(&target)
        .header(http::header::HOST, &addr)
        .body(http_body_util::Full::new(hyper::body::Bytes::new()))
    else {
        return false;
    };
    match tokio::time::timeout(Duration::from_millis(750), sender.send_request(req)).await {
        Ok(Ok(resp)) => resp.status().is_success(),
        _ => false,
    }
}

struct ParsedUrl {
    base_url: String,
    host: String,
    port: u16,
    base_path: String,
}

fn parse_http_base_url(raw: &str) -> Result<ParsedUrl, ConfigError> {
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ConfigError::InvalidUrl {
            url: redact_url(raw),
            reason: "URL must not contain whitespace or control characters".to_string(),
        });
    }
    let uri: http::Uri = raw.parse().map_err(|err| ConfigError::InvalidUrl {
        url: redact_url(raw),
        reason: format!("{err}"),
    })?;
    let scheme = uri.scheme_str().unwrap_or("");
    if scheme != "http" {
        return Err(ConfigError::InvalidUrl {
            url: redact_url(raw),
            reason: "only local http:// daemon URLs are supported by this CLI".to_string(),
        });
    }
    let authority = uri.authority().ok_or_else(|| ConfigError::InvalidUrl {
        url: redact_url(raw),
        reason: "URL is missing a host".to_string(),
    })?;
    if authority.as_str().contains('@') {
        return Err(ConfigError::InvalidUrl {
            url: redact_url(raw),
            reason: "URL must not embed credentials".to_string(),
        });
    }
    let host = authority.host().to_string();
    let port = authority.port_u16().unwrap_or(80);
    if uri.query().is_some() {
        return Err(ConfigError::InvalidUrl {
            url: redact_url(raw),
            reason: "base URL must not include a query string".to_string(),
        });
    }
    let base_path = uri.path().trim_end_matches('/').to_string();
    let base_url = format!("http://{authority}{base_path}");
    Ok(ParsedUrl {
        base_url,
        host,
        port,
        base_path,
    })
}

pub fn read_port_number(data_dir: &Path) -> Option<u16> {
    std::fs::read_to_string(data_dir.join(PORT_FILE))
        .ok()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&p| p != 0)
}

fn read_port_url(data_dir: &Path) -> Option<String> {
    read_port_number(data_dir).map(|port| format!("http://127.0.0.1:{port}"))
}

pub fn read_token_file(data_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(data_dir.join(TOKEN_FILE)).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Strip `#fragment` and `@userinfo` before echoing any URL into error text.
pub fn redact_url(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    if let Some((scheme, rest)) = without_fragment.split_once("://") {
        if let Some((_, host_and_path)) = rest.split_once('@') {
            return format!("{scheme}://[redacted]@{host_and_path}");
        }
    }
    without_fragment.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_rma_and_legacy_env_vars_with_priority_and_live_reload() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PORT_FILE), "43210\n").unwrap();
        std::fs::write(dir.path().join(TOKEN_FILE), "secret-from-file\n").unwrap();

        let env = EnvLookup::from_pairs([(ENV_RMA_DATA_DIR, dir.path().to_str().unwrap())]);
        let mut cfg = CliConfig::resolve(None, None, None, &env, true).unwrap();
        assert_eq!(cfg.base_url, "http://127.0.0.1:43210");
        assert_eq!(cfg.port, 43210);
        assert_eq!(cfg.token(), Some("secret-from-file"));
        assert!(cfg.url_from_port_file);
        assert!(!format!("{cfg:?}").contains("secret-from-file"));

        // Rotate port & token on disk (simulating desktop GUI handoff).
        std::fs::write(dir.path().join(PORT_FILE), "54321\n").unwrap();
        assert!(cfg.reload_from_data_dir());
        assert_eq!(cfg.port, 54321);
        assert_eq!(cfg.base_url, "http://127.0.0.1:54321");
        assert!(!cfg.reload_from_data_dir());

        // RMA_* overrides OPENREMOTE_* env vars.
        let env2 = EnvLookup::from_pairs([
            (ENV_DATA_DIR, dir.path().to_str().unwrap()),
            (ENV_API_URL, "http://localhost:9999"),
            (ENV_RMA_API_URL, "http://127.0.0.1:8888"),
            (ENV_TOKEN, "legacy-tok"),
            (ENV_RMA_TOKEN, "rma-tok"),
        ]);
        let cfg2 = CliConfig::resolve(None, None, None, &env2, true).unwrap();
        assert_eq!(cfg2.port, 8888);
        assert_eq!(cfg2.token(), Some("rma-tok"));
        assert!(!cfg2.url_from_port_file);

        // Explicit CLI flags override env.
        let cfg3 = CliConfig::resolve(
            Some("http://127.0.0.1:7777"),
            Some("flag-token"),
            None,
            &env2,
            true,
        )
        .unwrap();
        assert_eq!(cfg3.port, 7777);
        assert_eq!(cfg3.token(), Some("flag-token"));
    }

    #[test]
    fn missing_token_allowed_for_health_and_bad_urls_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PORT_FILE), "43210").unwrap();
        let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);

        assert!(CliConfig::resolve(None, None, None, &env, false).is_ok());
        assert!(matches!(
            CliConfig::resolve(None, None, None, &env, true).unwrap_err(),
            ConfigError::MissingToken { .. }
        ));

        for bad in [
            "https://example.com",
            "http://user:pass@127.0.0.1:4096",
            "http://127.0.0.1:4096?token=abc",
            "not-a-url",
        ] {
            let err = CliConfig::resolve(Some(bad), Some("tok"), None, &env, true).unwrap_err();
            let text = err.to_string();
            assert!(!text.contains("pass"), "must redact userinfo: {text}");
        }
        assert_eq!(
            redact_url("https://moreweb.space/g/room123#super-secret-key"),
            "https://moreweb.space/g/room123"
        );
    }
}
