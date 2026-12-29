//! Moving RMA on this computer to a newer release, only ever because one of
//! the owner's devices asked. The new program is fetched and checked while
//! everything works on; only then does the daemon end, and its keeper
//! (`keep.rs`) starts the new one, or the old one again if that fails.

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use openremote_core::{RELEASE, SessionStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::release::{self, Refused};
use crate::app::App;
use crate::app_updates::{is_newer_version, parse_stable_version};
use crate::keep::Kept;
use crate::shutdown::{self, note};

/// The release that waits for chats, so that it still does after a restart.
const WAITING: &str = "waiting.json";
const LOOK_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum When {
    /// At once, which stops the chats that work here.
    #[default]
    Now,
    /// Once no chat works here or waits for an answer.
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Fetching,
    Fetched,
    Restarting,
    Failed(Refused),
}

pub(super) struct Update {
    version: String,
    when: watch::Sender<When>,
    stage: Stage,
    work: Option<tokio::task::AbortHandle>,
}

#[derive(Serialize, Deserialize)]
struct Waiting {
    version: String,
}

type Answer = Result<(), (StatusCode, &'static str)>;

fn held(app: &App) -> std::sync::MutexGuard<'_, Option<Update>> {
    app.machine.update.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the console shows of the update that runs, waits, or went wrong last.
pub(super) fn view(app: &App) -> Value {
    if let Some(update) = held(app).as_ref() {
        let version = &update.version;
        return match update.stage {
            Stage::Restarting => json!({"state": "restarting", "version": version}),
            Stage::Failed(why) => json!({
                "state": "failed", "version": version, "back_on": RELEASE, "reason": why.as_str(),
            }),
            _ if *update.when.borrow() == When::Idle => {
                json!({"state": "waiting", "version": version})
            }
            _ => json!({"state": "downloading", "version": version}),
        };
    }
    let failed = crate::keep::kept().and_then(|kept| kept.place.record().failed);
    match failed.filter(|failed| is_newer_version(RELEASE, &failed.version)) {
        Some(failed) => json!({
            "state": "failed", "version": failed.version, "back_on": failed.back_on, "reason": "start",
        }),
        None => Value::Null,
    }
}

pub(super) fn begin(app: &Arc<App>, kept: &'static Kept, version: &str, when: When) -> Answer {
    let Some(version) = parse_stable_version(version) else {
        return Err((StatusCode::BAD_REQUEST, "That is not a release of RMA."));
    };
    if !is_newer_version(RELEASE, &version) {
        return Err((
            StatusCode::CONFLICT,
            "This computer already has that release or a newer one.",
        ));
    }
    let mut update = held(app);
    if let Some(update) = update.as_ref() {
        match update.stage {
            Stage::Failed(_) => {}
            Stage::Restarting => {
                return Err((StatusCode::CONFLICT, "RMA is restarting on this computer."));
            }
            _ if update.version == version => {
                update.when.send_replace(when);
                remember(app, &version, when);
                return Ok(());
            }
            _ => {
                if let Some(work) = &update.work {
                    work.abort();
                }
            }
        }
    }
    remember(app, &version, when);
    let (tell, asked) = watch::channel(when);
    let work = tokio::spawn(run(Arc::downgrade(app), kept, version.clone(), asked));
    *update = Some(Update {
        version,
        when: tell,
        stage: Stage::Fetching,
        work: Some(work.abort_handle()),
    });
    Ok(())
}

pub(super) fn cancel(app: &App) -> Answer {
    let mut update = held(app);
    if let Some(now) = update.as_ref() {
        if now.stage == Stage::Restarting {
            return Err((StatusCode::CONFLICT, "RMA is restarting on this computer."));
        }
        if let Some(work) = &now.work {
            work.abort();
        }
    }
    *update = None;
    forget(app);
    Ok(())
}

/// Goes on with an update that waited for chats when this computer went down.
pub(super) fn go_on(app: &Arc<App>, kept: &'static Kept) {
    let waiting = app.machine.ctx.read(WAITING).ok().flatten();
    let waiting: Option<Waiting> = waiting.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    if let Some(waiting) = waiting {
        if begin(app, kept, &waiting.version, When::Idle).is_err() {
            forget(app);
        }
    }
}

fn remember(app: &App, version: &str, when: When) {
    if when == When::Now {
        return forget(app);
    }
    let bytes = serde_json::to_vec(&Waiting {
        version: version.to_string(),
    });
    if let Ok(bytes) = bytes {
        if let Err(e) = app.machine.ctx.write_private(WAITING, &bytes) {
            note(&format!(
                "rma: could not write down the waiting update: {e}"
            ));
        }
    }
}

fn forget(app: &App) {
    if let Ok(file) = app.machine.ctx.path(WAITING) {
        let _ = std::fs::remove_file(file);
    }
}

fn stage(app: &App, stage: Stage) {
    if let Some(update) = held(app).as_mut() {
        update.stage = stage;
    }
}

async fn run(
    app: std::sync::Weak<App>,
    kept: &'static Kept,
    version: String,
    mut when: watch::Receiver<When>,
) {
    note(&format!("rma: getting {version}"));
    let got = release::fetch(&kept.place, &version).await;
    let Some(here) = app.upgrade() else { return };
    if let Err(why) = got {
        note(&format!(
            "rma: {version} was not installed ({})",
            why.as_str()
        ));
        stage(&here, Stage::Failed(why));
        return forget(&here);
    }
    stage(&here, Stage::Fetched);
    drop(here);
    loop {
        let Some(here) = app.upgrade() else { return };
        if *when.borrow_and_update() == When::Now || !busy(&here) {
            break;
        }
        drop(here);
        let _ = tokio::time::timeout(LOOK_EVERY, when.changed()).await;
    }
    // If the next release fails, this one is what to go back to. So the keeper
    // has to know that it works before it makes way.
    super::online(app.clone(), kept).await;
    let Some(here) = app.upgrade() else { return };
    if let Err(e) = kept.place.change_to(&version) {
        stage(&here, Stage::Failed(release::disk(e)));
        return forget(&here);
    }
    stage(&here, Stage::Restarting);
    forget(&here);
    shutdown::hand_over(&here, &format!("changing to {version}"));
}

/// Whether a chat works here, or waits for an answer that a restart would lose.
fn busy(app: &App) -> bool {
    let store = crate::supervisor::lock_recovering(&app.store);
    store.sessions().iter().any(|session| {
        matches!(
            session.status,
            SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
        ) && store.executes_here(session)
    })
}
