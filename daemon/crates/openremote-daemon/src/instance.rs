//! Single-instance metadata and graceful handoff between standalone `serve`
//! daemons (started by `rma-cli` / `rma-mcp`) and the desktop app's sidecar.
//!
//! `<data_dir>/daemon.json` records the currently active daemon's PID, mode
//! (`desktop` | `serve` | `agent`), loopback port, start timestamp, and version.
//! Cleanup checks ownership (PID / port) before removing files so an exiting
//! standalone daemon during a desktop handoff never deletes the newcomer's
//! `mcp-port` or `daemon.json`.

use std::io;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

/// Owner-only metadata file alongside `mcp-port` and `token`.
pub const INSTANCE_FILE: &str = "daemon.json";

const PROBE_TIMEOUT: Duration = Duration::from_millis(600);
const HANDOFF_WAIT_TOTAL: Duration = Duration::from_secs(4);
const HANDOFF_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How this daemon process was started and who owns its lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonMode {
    /// Sidecar owned by the desktop Tauri shell (hosts the built-in browser).
    Desktop,
    /// Standalone headless daemon for local CLI / MCP usage (no Cloud required).
    Serve,
    /// Long-running Cloud-enrolled machine service (`openremote-daemon agent`).
    Agent,
}

impl DaemonMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Serve => "serve",
            Self::Agent => "agent",
        }
    }
}

/// Metadata persisted in `<data_dir>/daemon.json` while a daemon is serving.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceRecord {
    pub pid: u32,
    pub mode: DaemonMode,
    pub port: u16,
    pub started_at_ms: i64,
    pub version: String,
}

/// Atomically write `<data_dir>/daemon.json` with owner-only permissions.
pub fn write_instance_file(data_dir: &Path, record: &InstanceRecord) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(record)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    openremote_core::fsx::write_private(&data_dir.join(INSTANCE_FILE), &bytes)
}

/// Read `<data_dir>/daemon.json` if present and valid.
pub fn read_instance_file(data_dir: &Path) -> Option<InstanceRecord> {
    let bytes = std::fs::read(data_dir.join(INSTANCE_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Remove `<data_dir>/daemon.json` only if it still names `expected_pid`.
pub fn remove_instance_file_if_pid(data_dir: &Path, expected_pid: u32) {
    if read_instance_file(data_dir).is_some_and(|rec| rec.pid == expected_pid) {
        let _ = std::fs::remove_file(data_dir.join(INSTANCE_FILE));
    }
}

/// Check whether a daemon is currently responding `200 OK` on `127.0.0.1:<port>/healthz`.
pub async fn probe_live_health(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let url = format!("http://127.0.0.1:{port}/healthz");
    let http = openremote_cloud::https::Http::new();
    match http
        .request_within(PROBE_TIMEOUT, "GET", &url, &[], None)
        .await
    {
        Ok(resp) => resp.status == 200,
        Err(_) => false,
    }
}

/// Ask an existing local daemon on `port` to shut down cleanly via
/// `POST /daemon/shutdown`.
async fn request_shutdown(port: u16, token: &str, reason: &str) -> bool {
    let url = format!("http://127.0.0.1:{port}/daemon/shutdown");
    let bearer = format!("Bearer {token}");
    let body = serde_json::to_vec(&json!({ "reason": reason })).unwrap_or_default();
    let http = openremote_cloud::https::Http::new();
    matches!(
        http.request_within(
            Duration::from_secs(2),
            "POST",
            &url,
            &[("authorization", bearer.as_str())],
            Some(("application/json", body)),
        )
        .await,
        Ok(resp) if (200..300).contains(&resp.status)
    )
}

fn read_existing_port(data_dir: &Path) -> Option<u16> {
    if let Some(rec) = read_instance_file(data_dir) {
        if rec.port != 0 {
            return Some(rec.port);
        }
    }
    std::fs::read_to_string(data_dir.join(crate::mcp_chat::PORT_FILE))
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p != 0)
}

/// Coordinate startup against any daemon already occupying `data_dir`.
///
/// - When starting in [`DaemonMode::Serve`], refuses if any healthy daemon is
///   already serving this `data_dir` (preventing duplicate SQLite/mesh owners).
/// - When starting in [`DaemonMode::Desktop`], if a standalone [`DaemonMode::Serve`]
///   daemon currently holds `data_dir`, asks it to hand off gracefully and waits
///   briefly for it to stop so the desktop sidecar can take over `mcp-port`
///   with browser hosting enabled.
pub async fn prepare_startup(
    data_dir: &Path,
    incoming: DaemonMode,
    token: &str,
) -> Result<(), String> {
    let record = read_instance_file(data_dir);
    let existing_mode = record.as_ref().map(|r| r.mode);
    // Only `serve` acts on whoever holds the folder, and the app only on a
    // `serve` daemon. Asking a port nobody listens on any more costs the
    // whole timeout, on every start after a crash.
    let asks = match incoming {
        DaemonMode::Serve => true,
        DaemonMode::Desktop => existing_mode == Some(DaemonMode::Serve),
        DaemonMode::Agent => false,
    };
    if !asks {
        return Ok(());
    }
    let Some(port) = read_existing_port(data_dir) else {
        return Ok(());
    };
    if !probe_live_health(port).await {
        return Ok(());
    }

    match incoming {
        DaemonMode::Serve => {
            let label = existing_mode.map(DaemonMode::as_str).unwrap_or("unknown");
            Err(format!(
                "another RMA daemon is already listening on 127.0.0.1:{port} (mode: {label})"
            ))
        }
        DaemonMode::Desktop => {
            if existing_mode == Some(DaemonMode::Serve) && !token.is_empty() {
                crate::shutdown::note(&format!(
                    "openremote-daemon: handing off from standalone serve daemon on 127.0.0.1:{port}"
                ));
                if request_shutdown(port, token, "desktop_handoff").await {
                    let deadline = tokio::time::Instant::now() + HANDOFF_WAIT_TOTAL;
                    while tokio::time::Instant::now() < deadline {
                        if !probe_live_health(port).await {
                            break;
                        }
                        tokio::time::sleep(HANDOFF_POLL_INTERVAL).await;
                    }
                }
            }
            Ok(())
        }
        DaemonMode::Agent => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_file_roundtrips_and_only_owner_pid_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let rec = InstanceRecord {
            pid: 4242,
            mode: DaemonMode::Serve,
            port: 19999,
            started_at_ms: 1_700_000_000_000,
            version: "0.4.0".into(),
        };
        write_instance_file(dir.path(), &rec).unwrap();
        assert_eq!(read_instance_file(dir.path()), Some(rec.clone()));

        // A different PID must not delete the newcomer's metadata.
        remove_instance_file_if_pid(dir.path(), 9999);
        assert_eq!(read_instance_file(dir.path()), Some(rec));

        // The owning PID removes it cleanly.
        remove_instance_file_if_pid(dir.path(), 4242);
        assert_eq!(read_instance_file(dir.path()), None);
    }

    #[tokio::test]
    async fn stale_port_file_does_not_block_serve_startup() {
        let dir = tempfile::tempdir().unwrap();
        // Bind and immediately drop a loopback listener to obtain a closed port.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let closed_port = listener.local_addr().unwrap().port();
        drop(listener);

        write_instance_file(
            dir.path(),
            &InstanceRecord {
                pid: 12345,
                mode: DaemonMode::Serve,
                port: closed_port,
                started_at_ms: 1,
                version: "0.4.0".into(),
            },
        )
        .unwrap();

        assert!(
            prepare_startup(dir.path(), DaemonMode::Serve, "tok")
                .await
                .is_ok()
        );
    }
}
