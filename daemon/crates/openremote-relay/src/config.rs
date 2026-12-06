//! Runtime configuration for `openremote-relay`, parsed from environment
//! variables with optional CLI flag overrides.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use thiserror::Error;

/// Default bind address (loopback; override with `0.0.0.0:8787` in containers).
pub const DEFAULT_BIND: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 8787);

/// Default maximum concurrent active rooms (mesh accounts + guest rooms).
pub const DEFAULT_MAX_ROOMS: usize = 1024;

/// Default maximum concurrent WebSocket connections across the entire relay.
pub const DEFAULT_MAX_CLIENTS: usize = 4096;

/// Default maximum concurrent WebSocket connections from one remote IP address.
pub const DEFAULT_MAX_CLIENTS_PER_IP: usize = 64;

/// Default maximum concurrent WebSocket connections inside one account room.
pub const DEFAULT_MAX_CLIENTS_PER_ROOM: usize = 64;

/// Default maximum binary frame size: 16-byte peer UUID + 64 KiB Noise frame.
pub const DEFAULT_MAX_FRAME_BYTES: usize = 16 + 65_536;

/// Lower bound for configured frame ceilings so valid headers fit.
pub const MIN_FRAME_BYTES: usize = 64;

/// Hard upper bound for configured frame ceilings (4 MiB).
pub const HARD_MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Default idle disconnect timeout in seconds.
pub const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 90;

/// Minimum idle disconnect timeout in seconds.
pub const MIN_IDLE_TIMEOUT_SECS: u64 = 5;

/// Maximum guest QR ciphertext packet size accepted over HTTP POST (matches
/// `openremote-daemon`'s guest host frame ceiling).
pub const MAX_GUEST_PACKET_BYTES: usize = 2048;

/// Errors returned while parsing or validating [`RelayConfig`].
#[derive(Debug, Error, Eq, PartialEq)]
pub enum ConfigError {
    #[error("help requested")]
    HelpRequested,
    #[error("version requested")]
    VersionRequested,
    #[error("invalid bind address '{0}' (expected HOST:PORT such as 0.0.0.0:8787)")]
    InvalidBind(String),
    #[error("invalid value for {name}: {reason}")]
    InvalidValue { name: &'static str, reason: String },
    #[error("unknown argument '{0}' (run with --help for options)")]
    UnknownFlag(String),
    #[error("flag '{0}' requires a value")]
    MissingFlagValue(String),
}

/// Hardened runtime configuration for `openremote-relay`.
#[derive(Clone, Eq, PartialEq)]
pub struct RelayConfig {
    pub bind: SocketAddr,
    pub max_rooms: usize,
    pub max_clients: usize,
    pub max_clients_per_ip: usize,
    pub max_clients_per_room: usize,
    pub max_frame_bytes: usize,
    pub idle_timeout_secs: u64,
    pub admin_token: Option<String>,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            bind: DEFAULT_BIND,
            max_rooms: DEFAULT_MAX_ROOMS,
            max_clients: DEFAULT_MAX_CLIENTS,
            max_clients_per_ip: DEFAULT_MAX_CLIENTS_PER_IP,
            max_clients_per_room: DEFAULT_MAX_CLIENTS_PER_ROOM,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
            idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            admin_token: None,
        }
    }
}

impl fmt::Debug for RelayConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RelayConfig")
            .field("bind", &self.bind)
            .field("max_rooms", &self.max_rooms)
            .field("max_clients", &self.max_clients)
            .field("max_clients_per_ip", &self.max_clients_per_ip)
            .field("max_clients_per_room", &self.max_clients_per_room)
            .field("max_frame_bytes", &self.max_frame_bytes)
            .field("idle_timeout_secs", &self.idle_timeout_secs)
            .field(
                "admin_token",
                &if self.admin_token.is_some() {
                    "[REDACTED]"
                } else {
                    "None"
                },
            )
            .finish()
    }
}

impl RelayConfig {
    /// Parses configuration from process environment variables and `std::env::args`.
    pub fn from_process() -> Result<Self, ConfigError> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::from_env_and_args(args, |key| std::env::var(key).ok())
    }

    /// Pure parser accepting explicit CLI arguments and an environment lookup
    /// closure for deterministic testing.
    pub fn from_env_and_args<I, S, F>(args: I, env_get: F) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
        F: Fn(&str) -> Option<String>,
    {
        let mut cfg = Self::default();

        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_BIND") {
            cfg.bind = parse_bind(&raw)?;
        }
        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_MAX_ROOMS") {
            cfg.max_rooms = parse_usize_min("OPENREMOTE_RELAY_MAX_ROOMS", &raw, 1)?;
        }
        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_MAX_CLIENTS") {
            cfg.max_clients = parse_usize_min("OPENREMOTE_RELAY_MAX_CLIENTS", &raw, 1)?;
        }
        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_MAX_CLIENTS_PER_IP") {
            cfg.max_clients_per_ip =
                parse_usize_min("OPENREMOTE_RELAY_MAX_CLIENTS_PER_IP", &raw, 1)?;
        }
        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_MAX_CLIENTS_PER_ROOM") {
            cfg.max_clients_per_room =
                parse_usize_min("OPENREMOTE_RELAY_MAX_CLIENTS_PER_ROOM", &raw, 1)?;
        }
        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_MAX_FRAME_BYTES") {
            cfg.max_frame_bytes = parse_frame_bytes("OPENREMOTE_RELAY_MAX_FRAME_BYTES", &raw)?;
        }
        if let Some(raw) = env_non_empty(&env_get, "OPENREMOTE_RELAY_IDLE_TIMEOUT_SECS") {
            cfg.idle_timeout_secs = parse_u64_min(
                "OPENREMOTE_RELAY_IDLE_TIMEOUT_SECS",
                &raw,
                MIN_IDLE_TIMEOUT_SECS,
            )?;
        }
        if let Some(raw) = env_get("OPENREMOTE_RELAY_ADMIN_TOKEN") {
            let trimmed = raw.trim().to_string();
            if !trimmed.is_empty() {
                cfg.admin_token = Some(trimmed);
            }
        }

        let collected: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
        let mut i = 0;
        while i < collected.len() {
            let arg = collected[i].as_str();
            match arg {
                "-h" | "--help" => return Err(ConfigError::HelpRequested),
                "-V" | "--version" => return Err(ConfigError::VersionRequested),
                "--bind" => {
                    let val = next_value(&collected, &mut i, "--bind")?;
                    cfg.bind = parse_bind(&val)?;
                }
                "--max-rooms" => {
                    let val = next_value(&collected, &mut i, "--max-rooms")?;
                    cfg.max_rooms = parse_usize_min("--max-rooms", &val, 1)?;
                }
                "--max-clients" => {
                    let val = next_value(&collected, &mut i, "--max-clients")?;
                    cfg.max_clients = parse_usize_min("--max-clients", &val, 1)?;
                }
                "--max-clients-per-ip" => {
                    let val = next_value(&collected, &mut i, "--max-clients-per-ip")?;
                    cfg.max_clients_per_ip = parse_usize_min("--max-clients-per-ip", &val, 1)?;
                }
                "--max-clients-per-room" => {
                    let val = next_value(&collected, &mut i, "--max-clients-per-room")?;
                    cfg.max_clients_per_room = parse_usize_min("--max-clients-per-room", &val, 1)?;
                }
                "--max-frame-bytes" => {
                    let val = next_value(&collected, &mut i, "--max-frame-bytes")?;
                    cfg.max_frame_bytes = parse_frame_bytes("--max-frame-bytes", &val)?;
                }
                "--idle-timeout-secs" => {
                    let val = next_value(&collected, &mut i, "--idle-timeout-secs")?;
                    cfg.idle_timeout_secs =
                        parse_u64_min("--idle-timeout-secs", &val, MIN_IDLE_TIMEOUT_SECS)?;
                }
                "--admin-token" => {
                    let val = next_value(&collected, &mut i, "--admin-token")?;
                    let trimmed = val.trim().to_string();
                    if trimmed.is_empty() {
                        return Err(ConfigError::InvalidValue {
                            name: "--admin-token",
                            reason: "cannot be empty".to_string(),
                        });
                    }
                    cfg.admin_token = Some(trimmed);
                }
                other => return Err(ConfigError::UnknownFlag(other.to_string())),
            }
            i += 1;
        }

        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates numeric invariants on the configuration.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.max_rooms == 0 {
            return Err(ConfigError::InvalidValue {
                name: "max_rooms",
                reason: "must be at least 1".to_string(),
            });
        }
        if self.max_clients == 0 {
            return Err(ConfigError::InvalidValue {
                name: "max_clients",
                reason: "must be at least 1".to_string(),
            });
        }
        if self.max_clients_per_ip == 0 {
            return Err(ConfigError::InvalidValue {
                name: "max_clients_per_ip",
                reason: "must be at least 1".to_string(),
            });
        }
        if self.max_clients_per_room == 0 {
            return Err(ConfigError::InvalidValue {
                name: "max_clients_per_room",
                reason: "must be at least 1".to_string(),
            });
        }
        if self.max_frame_bytes < MIN_FRAME_BYTES || self.max_frame_bytes > HARD_MAX_FRAME_BYTES {
            return Err(ConfigError::InvalidValue {
                name: "max_frame_bytes",
                reason: format!("must be in {MIN_FRAME_BYTES}..={HARD_MAX_FRAME_BYTES}"),
            });
        }
        if self.idle_timeout_secs < MIN_IDLE_TIMEOUT_SECS {
            return Err(ConfigError::InvalidValue {
                name: "idle_timeout_secs",
                reason: format!("must be at least {MIN_IDLE_TIMEOUT_SECS}"),
            });
        }
        Ok(())
    }

    /// Returns the configured idle timeout as a [`Duration`].
    pub fn idle_timeout(&self) -> Duration {
        Duration::from_secs(self.idle_timeout_secs)
    }
}

/// Human-readable CLI usage text printed for `--help`.
pub fn usage_text() -> &'static str {
    "\
openremote-relay - zero-knowledge relay for OpenRemote Cloud Noise links and Guest QR pairing

USAGE:
  openremote-relay [OPTIONS]

OPTIONS:
  --bind <ADDR>                   Bind address (env: OPENREMOTE_RELAY_BIND, default: 127.0.0.1:8787)
  --max-rooms <N>                 Max active rooms (env: OPENREMOTE_RELAY_MAX_ROOMS, default: 1024)
  --max-clients <N>               Max concurrent sockets (env: OPENREMOTE_RELAY_MAX_CLIENTS, default: 4096)
  --max-clients-per-ip <N>        Max sockets per IP (env: OPENREMOTE_RELAY_MAX_CLIENTS_PER_IP, default: 64)
  --max-clients-per-room <N>      Max sockets per room (env: OPENREMOTE_RELAY_MAX_CLIENTS_PER_ROOM, default: 64)
  --max-frame-bytes <N>           Max binary frame bytes (env: OPENREMOTE_RELAY_MAX_FRAME_BYTES, default: 65552)
  --idle-timeout-secs <N>         Idle socket timeout seconds (env: OPENREMOTE_RELAY_IDLE_TIMEOUT_SECS, default: 90)
  --admin-token <TOKEN>           Enable admin endpoints (prefer env: OPENREMOTE_RELAY_ADMIN_TOKEN)
  -h, --help                      Show this help message
  -V, --version                   Show version
"
}

fn env_non_empty<F: Fn(&str) -> Option<String>>(env_get: &F, key: &str) -> Option<String> {
    env_get(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn next_value(args: &[String], idx: &mut usize, flag: &str) -> Result<String, ConfigError> {
    if *idx + 1 >= args.len() {
        return Err(ConfigError::MissingFlagValue(flag.to_string()));
    }
    *idx += 1;
    Ok(args[*idx].clone())
}

fn parse_bind(raw: &str) -> Result<SocketAddr, ConfigError> {
    raw.trim()
        .parse::<SocketAddr>()
        .map_err(|_| ConfigError::InvalidBind(raw.to_string()))
}

fn parse_usize_min(name: &'static str, raw: &str, min: usize) -> Result<usize, ConfigError> {
    let val: usize = raw.trim().parse().map_err(|_| ConfigError::InvalidValue {
        name,
        reason: format!("expected positive integer, got '{raw}'"),
    })?;
    if val < min {
        return Err(ConfigError::InvalidValue {
            name,
            reason: format!("must be at least {min}"),
        });
    }
    Ok(val)
}

fn parse_u64_min(name: &'static str, raw: &str, min: u64) -> Result<u64, ConfigError> {
    let val: u64 = raw.trim().parse().map_err(|_| ConfigError::InvalidValue {
        name,
        reason: format!("expected positive integer, got '{raw}'"),
    })?;
    if val < min {
        return Err(ConfigError::InvalidValue {
            name,
            reason: format!("must be at least {min}"),
        });
    }
    Ok(val)
}

fn parse_frame_bytes(name: &'static str, raw: &str) -> Result<usize, ConfigError> {
    let val = parse_usize_min(name, raw, MIN_FRAME_BYTES)?;
    if val > HARD_MAX_FRAME_BYTES {
        return Err(ConfigError::InvalidValue {
            name,
            reason: format!("must be at most {HARD_MAX_FRAME_BYTES}"),
        });
    }
    Ok(val)
}
