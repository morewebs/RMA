//! This computer as one of the account's machines: what it says about itself
//! ([`facts`]), and what the owner's other devices may do to RMA on it: change
//! its name, start RMA again, read its log, and move it to a newer release
//! ([`update`]).

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use openremote_core::RELEASE;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::{FeatureContext, Mounted, OpenApiPart, Registration};
use crate::app::App;
use crate::http::error;
use crate::instance::DaemonMode;
use crate::keep::{self, Kept};
use crate::shutdown::{self, note};

mod facts;
mod openapi;
mod release;
mod update;

pub(crate) const ID: &str = "machine";

/// The most of the log that another device reads.
const LOG_BYTES: u64 = 64 * 1024;
/// How long a status may wait for the first look at the newest release.
const FIRST_LOOK: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);
const LOOK_AFTER_FAILURE: Duration = Duration::from_secs(5 * 60);

pub(super) const REGISTRATION: Registration = Registration {
    id: ID,
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/machine/status", get(status))
                .route("/machine/update", post(start_update).delete(cancel_update))
                .route("/machine/restart", post(restart))
                .route("/machine/log", get(log))
                .route("/machine/name", put(rename)),
        )
    },
    openapi: || OpenApiPart {
        paths: openapi::paths(),
        schemas: openapi::schemas(),
    },
};

pub(crate) struct ThisMachine {
    ctx: FeatureContext,
    facts: facts::Facts,
    update: Mutex<Option<update::Update>>,
    newest: Newest,
}

impl ThisMachine {
    pub(crate) fn new(ctx: FeatureContext) -> Self {
        Self {
            ctx,
            facts: facts::Facts::default(),
            update: Mutex::new(None),
            newest: Newest::default(),
        }
    }

    /// Tells the keeper that a new release came online, and goes on with an
    /// update that waited for chats when this computer went down.
    pub(crate) fn start(app: &Arc<App>) {
        let Some(kept) = keep::kept() else { return };
        tokio::spawn(online(Arc::downgrade(app), kept));
        update::go_on(app, kept);
    }
}

/// Waits until a release on trial is online, and tells the keeper. One that
/// has passed its trial has nothing to wait for.
async fn online(app: Weak<App>, kept: &'static Kept) {
    if !kept.on_trial() {
        return;
    }
    while let Some(app) = app.upgrade() {
        if app.cloud.phase() == openremote_cloud::Phase::Online {
            if let Err(e) = kept.online() {
                note(&format!("rma: could not say that it is online: {e}"));
            }
            return;
        }
        drop(app);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// The newest release for this computer, looked up only when somebody asks for
/// the status, and at most once an hour.
#[derive(Default)]
struct Newest {
    version: Arc<Mutex<Option<String>>>,
    looked: Mutex<Option<(Instant, watch::Receiver<Option<bool>>)>>,
}

impl Newest {
    async fn version(&self) -> Option<String> {
        let mut looking = {
            let mut looked = self.looked.lock().unwrap_or_else(|e| e.into_inner());
            let fresh = looked.as_ref().filter(|(at, found)| {
                let good_for = match *found.borrow() {
                    Some(false) => LOOK_AFTER_FAILURE,
                    _ => LOOK_AGAIN,
                };
                at.elapsed() < good_for
            });
            match fresh {
                Some((_, found)) => found.clone(),
                None => {
                    let (tell, found) = watch::channel(None);
                    let version = Arc::clone(&self.version);
                    tokio::spawn(async move {
                        let answer = release::newest().await;
                        if let Ok(newest) = &answer {
                            *version.lock().unwrap_or_else(|e| e.into_inner()) = newest.clone();
                        }
                        let _ = tell.send(Some(answer.is_ok()));
                    });
                    *looked = Some((Instant::now(), found.clone()));
                    found
                }
            }
        };
        let known = || {
            self.version
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        };
        if known().is_none() {
            let _ = tokio::time::timeout(FIRST_LOOK, looking.wait_for(Option::is_some)).await;
        }
        known()
    }
}

/// How RMA is updated on this computer: from here by the owner's devices, by
/// the app it came with, or by hand once, for a daemon that nothing keeps.
fn updates(app: &App) -> &'static str {
    match app.mode.get() {
        Some(DaemonMode::Agent) if keep::kept().is_some() && release::possible() => "here",
        Some(DaemonMode::Agent) => "hand",
        _ => "app",
    }
}

fn keeps(app: &App) -> &'static str {
    match keep::kept() {
        Some(kept) if kept.boot || facts::lingers() => "always",
        Some(_) => "login",
        None if app.mode.get() == Some(&DaemonMode::Agent) => "login",
        None => "app",
    }
}

async fn status(State(app): State<Arc<App>>) -> Response {
    let me = &app.machine;
    let (updates, keeps) = (updates(&app), keeps(&app));
    let latest = match updates {
        "app" => None,
        _ => me.newest.version().await,
    };
    let latest = latest.filter(|version| crate::app_updates::is_newer_version(RELEASE, version));
    let facts = me.facts.read(&app.data_dir, keeps).await;
    let name = app
        .cloud
        .mesh()
        .and_then(|mesh| mesh.peer(mesh.me()))
        .map_or_else(|| app.cloud.config().device_name.clone(), |me| me.name);
    let mut body = json!({
        "name": name,
        "system": std::env::consts::OS,
        "arch": if cfg!(target_arch = "aarch64") { "arm64" } else { std::env::consts::ARCH },
        "release": RELEASE,
        "started_at_ms": app.started_at_ms,
        "latest": latest,
        "updates": updates,
        "update": update::view(&app),
        "keeps": keeps,
    });
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let terminals = app.terminals.clone();
        let running = tokio::task::spawn_blocking(move || super::terminals::running(&terminals));
        body["terminals"] = running.await.unwrap_or(0).into();
    }
    if let (Value::Object(body), Value::Object(facts)) = (&mut body, facts) {
        body.extend(facts);
    }
    Json(body).into_response()
}

#[derive(Deserialize)]
struct UpdateBody {
    version: String,
    #[serde(default)]
    when: update::When,
}

async fn start_update(State(app): State<Arc<App>>, Json(body): Json<UpdateBody>) -> Response {
    let Some(kept) = keep::kept().filter(|_| updates(&app) == "here") else {
        return error(
            StatusCode::CONFLICT,
            "RMA on this computer cannot update itself.",
        );
    };
    match update::begin(&app, kept, &body.version, body.when) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({"ok": true}))).into_response(),
        Err((status, why)) => error(status, why),
    }
}

async fn cancel_update(State(app): State<Arc<App>>) -> Response {
    match update::cancel(&app) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err((status, why)) => error(status, why),
    }
}

async fn restart(State(app): State<Arc<App>>) -> Response {
    if keep::kept().is_none() {
        return error(
            StatusCode::CONFLICT,
            "RMA on this computer can only be restarted there.",
        );
    }
    shutdown::hand_over(&app, "restarting");
    (StatusCode::ACCEPTED, Json(json!({"ok": true}))).into_response()
}

fn redacted_log(app: &App, kept: &Kept) -> std::io::Result<String> {
    let text = kept.place.log_tail(LOG_BYTES)?;
    Ok(app.bots.redactor.redact(&text))
}

async fn log(State(app): State<Arc<App>>) -> Response {
    let Some(kept) = keep::kept() else {
        return error(
            StatusCode::CONFLICT,
            "RMA on this computer keeps no log of its own.",
        );
    };
    match redacted_log(&app, kept) {
        Ok(text) => Json(json!({"text": text})).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The log could not be read.",
        ),
    }
}

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

/// The name as the account takes it.
fn checked_name(name: &str) -> Option<&str> {
    let name = name.trim();
    let fits = (1..=64).contains(&name.chars().count()) && !name.chars().any(char::is_control);
    fits.then_some(name)
}

async fn rename(State(app): State<Arc<App>>, Json(body): Json<NameBody>) -> Response {
    let Some(name) = checked_name(&body.name) else {
        return error(StatusCode::BAD_REQUEST, "A name has 1 to 64 characters.");
    };
    let (Some(credential), Some(id)) = (app.cloud.device_credential(), app.cloud.device_id())
    else {
        return error(StatusCode::CONFLICT, "This computer is not in your Cloud.");
    };
    let registry = app.cloud.registry();
    match registry
        .patch(&credential, &id.to_string(), &json!({"name": name}))
        .await
    {
        Ok(_) => {
            if let Some(mesh) = app.cloud.mesh() {
                mesh.refresh_now();
            }
            Json(json!({"name": name})).into_response()
        }
        Err(e) => error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::checked_name;

    #[test]
    fn a_name_is_what_the_account_takes() {
        assert_eq!(checked_name("  build box "), Some("build box"));
        assert_eq!(checked_name(&"ä".repeat(64)).map(str::len), Some(128));
        for bad in ["", "   ", "two\nlines", &"x".repeat(65)] {
            assert_eq!(checked_name(bad), None, "{bad:?}");
        }
    }
}
