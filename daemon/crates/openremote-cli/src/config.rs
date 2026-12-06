//! Daemon connection discovery: CLI flags, environment variables, and local
//! data-directory files (`mcp-port` and `token`).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// File in `<data_dir>` where `openremote-daemon` publishes its loopback port.
pub const PORT_FILE: &str = "mcp-port";

/// File in `<data_dir>` where `openremote-daemon` stores its bearer token.
pub const TOKEN_FILE: &str = "token";

/// Environment variable overrides honored by the CLI.
pub const ENV_API_URL: &str = "OPENREMOTE_API_URL";
pub const ENV_TOKEN: &str = "OPENREMOTE_TOKEN";
pub const ENV_DATA_DIR: &str = "OPENREMOTE_DATA_DIR";
pub const ENV_CHAT_ID: &str = "OPENREMOTE_CHAT_ID";

/// Failures when discovering or validating daemon connection settings.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("invalid daemon URL '{url}': {reason}")]
    InvalidUrl { url: String, reason: String },
    #[error(
        "could not determine daemon URL: set {ENV_API_URL} or start openremote-daemon (checked {})",
        port_file.display()
    )]
    MissingUrl { port_file: PathBuf },
    #[error(
        "could not read daemon token: set {ENV_TOKEN} or ensure {} is readable",
        token_file.display()
    )]
    MissingToken { token_file: PathBuf },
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

    /// Resolve the OpenRemote data directory (`OPENREMOTE_DATA_DIR` or
    /// `~/.openremote`), matching `openremote-daemon`'s `default_data_dir`.
    pub fn default_data_dir(&self) -> PathBuf {
        if let Some(dir) = self.get(ENV_DATA_DIR) {
            if !dir.trim().is_empty() {
                return PathBuf::from(dir);
            }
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
            .finish()
    }
}

impl CliConfig {
    /// Resolve connection parameters from CLI overrides, environment variables,
    /// and local `<data_dir>` files.
    ///
    /// When `require_token` is `false` (for `/healthz`), a missing token file is
    /// tolerated cleanly so health checks work before sign-in or token setup.
    pub fn resolve(
        url_override: Option<&str>,
        token_override: Option<&str>,
        data_dir_override: Option<&Path>,
        env: &EnvLookup,
        require_token: bool,
    ) -> Result<Self, ConfigError> {
        let data_dir = data_dir_override
            .map(Path::to_path_buf)
            .unwrap_or_else(|| env.default_data_dir());

        let raw_url = url_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                env.get(ENV_API_URL)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| read_port_url(&data_dir));

        let raw_url = match raw_url {
            Some(url) => url,
            None => {
                return Err(ConfigError::MissingUrl {
                    port_file: data_dir.join(PORT_FILE),
                });
            }
        };

        let parsed = parse_http_base_url(&raw_url)?;

        let token = token_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| {
                env.get(ENV_TOKEN)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| read_token_file(&data_dir));

        if require_token && token.is_none() {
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

        Ok(Self {
            base_url: parsed.base_url,
            host: parsed.host,
            port: parsed.port,
            base_path: parsed.base_path,
            token,
            data_dir,
        })
    }

    /// Bearer token for `Authorization` headers, if available.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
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

fn read_port_url(data_dir: &Path) -> Option<String> {
    let port = std::fs::read_to_string(data_dir.join(PORT_FILE))
        .ok()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&p| p != 0)?;
    Some(format!("http://127.0.0.1:{port}"))
}

fn read_token_file(data_dir: &Path) -> Option<String> {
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
    fn resolves_from_data_dir_files_and_prefers_env_and_cli_overrides() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PORT_FILE), "43210\n").unwrap();
        std::fs::write(dir.path().join(TOKEN_FILE), "secret-from-file\n").unwrap();

        let env = EnvLookup::from_pairs([(ENV_DATA_DIR, dir.path().to_str().unwrap())]);
        let cfg = CliConfig::resolve(None, None, None, &env, true).unwrap();
        assert_eq!(cfg.base_url, "http://127.0.0.1:43210");
        assert_eq!(cfg.host, "127.0.0.1");
        assert_eq!(cfg.port, 43210);
        assert_eq!(cfg.token(), Some("secret-from-file"));
        assert!(!format!("{cfg:?}").contains("secret-from-file"));

        // Env overrides file values.
        let env2 = EnvLookup::from_pairs([
            (ENV_DATA_DIR, dir.path().to_str().unwrap()),
            (ENV_API_URL, "http://localhost:9999/"),
            (ENV_TOKEN, "secret-from-env"),
        ]);
        let cfg2 = CliConfig::resolve(None, None, None, &env2, true).unwrap();
        assert_eq!(cfg2.base_url, "http://localhost:9999");
        assert_eq!(cfg2.port, 9999);
        assert_eq!(cfg2.token(), Some("secret-from-env"));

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
