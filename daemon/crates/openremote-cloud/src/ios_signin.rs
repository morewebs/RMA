//! iOS can reclaim the app while the browser is in front. Keep the latest
//! browser handoff in the app's private, non-backed-up temporary directory.
//! Never save the callback URL, authorization code, or email challenge.

use super::{CloudConfig, Pending, SIGN_IN_WINDOW, config};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize)]
struct Handoff {
    issuer: String,
    api: String,
    state: String,
    verifier: String,
    started_ms: i64,
}

fn path(config: &CloudConfig, data_dir: &Path) -> Option<PathBuf> {
    if config.platform != "ios"
        || config.redirect_uri.as_deref() != Some(config::APP_REDIRECT)
        || config.client_id != config::CLIENT_ID
    {
        return None;
    }
    // On a host running the phone integration tests, isolate each test.
    let dir = if cfg!(target_os = "ios") {
        std::env::temp_dir()
    } else {
        data_dir.to_path_buf()
    };
    Some(dir.join("rma-ios-signin.json"))
}

pub(super) fn save(config: &CloudConfig, dir: &Path, pending: &Pending) {
    let Some(file) = path(config, dir) else {
        return;
    };
    let handoff = Handoff {
        issuer: config.auth_issuer.clone(),
        api: config.api_base.clone(),
        state: pending.state.clone(),
        verifier: pending.verifier.clone(),
        started_ms: openremote_core::now_ms(),
    };
    // If temporary storage is unavailable, live sign-in still works.
    let _ = std::fs::remove_file(&file);
    if let Ok(bytes) = serde_json::to_vec(&handoff) {
        let _ = openremote_core::fsx::write_private(&file, &bytes);
    }
}

pub(super) fn clear(config: &CloudConfig, dir: &Path) {
    if let Some(file) = path(config, dir) {
        let _ = std::fs::remove_file(file);
    }
}

pub(super) fn restore(config: &CloudConfig, dir: &Path) -> Option<Pending> {
    let file = path(config, dir)?;
    let bytes = std::fs::read(&file).ok()?;
    // iOS may reclaim us again before the browser returns. Keep the original
    // deadline until the callback is consumed or the user cancels.
    let pending = decode(config, &bytes);
    if pending.is_none() {
        let _ = std::fs::remove_file(file);
    }
    pending
}

fn decode(config: &CloudConfig, bytes: &[u8]) -> Option<Pending> {
    let saved: Handoff = serde_json::from_slice(bytes).ok()?;
    let elapsed = openremote_core::now_ms().checked_sub(saved.started_ms)?;
    let age = Duration::from_millis(elapsed.try_into().ok()?);
    if age >= SIGN_IN_WINDOW || saved.issuer != config.auth_issuer || saved.api != config.api_base {
        return None;
    }
    Some(Pending {
        state: saved.state,
        verifier: saved.verifier,
        redirect_uri: config::APP_REDIRECT.into(),
        started: Instant::now().checked_sub(age)?,
        email_id: None,
    })
}
