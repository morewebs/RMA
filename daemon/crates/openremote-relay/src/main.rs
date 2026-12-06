//! Standalone `openremote-relay` binary entrypoint.
//!
//! Logs only non-sensitive startup parameters and lifecycle events to stderr;
//! never logs admin tokens, device credentials, room identifiers, or message
//! payloads.

use std::process::ExitCode;

use openremote_relay::{ConfigError, RelayConfig, RelayState, serve_with_listener, usage_text};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    let config = match RelayConfig::from_process() {
        Ok(cfg) => cfg,
        Err(ConfigError::HelpRequested) => {
            print!("{}", usage_text());
            return ExitCode::SUCCESS;
        }
        Err(ConfigError::VersionRequested) => {
            println!("openremote-relay {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("openremote-relay: {err}");
            return ExitCode::from(2);
        }
    };

    let listener = match TcpListener::bind(config.bind).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("openremote-relay: failed to bind {}: {err}", config.bind);
            return ExitCode::from(1);
        }
    };
    let bound = listener.local_addr().unwrap_or(config.bind);

    // Log only non-sensitive operational limits; never log tokens or payloads.
    eprintln!(
        "openremote-relay: listening on {bound} (max_rooms={}, max_clients={}, max_clients_per_ip={}, max_frame_bytes={}, idle_timeout_secs={}, admin_enabled={})",
        config.max_rooms,
        config.max_clients,
        config.max_clients_per_ip,
        config.max_frame_bytes,
        config.idle_timeout_secs,
        config.admin_token.is_some(),
    );

    let state = RelayState::new(config);
    if let Err(err) = serve_with_listener(listener, state, shutdown_signal()).await {
        eprintln!("openremote-relay: server error: {err}");
        return ExitCode::from(1);
    }
    eprintln!("openremote-relay: stopped cleanly");
    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
