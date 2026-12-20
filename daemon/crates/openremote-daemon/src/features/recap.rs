//! Local Week in Review storage and console routes. Never mounted on the peer allowlist.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use openremote_core::{Event, EventPayload, SessionId, fsx};
use openremote_recap::{
    Capture, History, HistoryView, MAX_FILE_BYTES, Origin, Recorder, SCHEMA_VERSION,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Mounted, OpenApiPart, Registration};
use crate::app::App;
use crate::supervisor::{Supervisor, lock_recovering};

const FILE: &str = "recap.json";
const CORRUPT_PREFIX: &str = "recap.json.corrupt-";

pub(super) const REGISTRATION: Registration = Registration {
    id: "recap",
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/recap/history", get(history).delete(clear))
                .route("/recap/prefs", axum::routing::put(prefs))
                .route("/recap/shown", axum::routing::post(shown)),
        )
    },
    openapi: || OpenApiPart {
        paths: json!({
            "/recap/history": {
                "get": {"operationId": "recapHistory", "summary": "Read local weekly counts", "responses": {"200": {"description": "Local counts and preferences"}}},
                "delete": {"operationId": "clearRecapHistory", "summary": "Clear local weekly counts", "responses": {"204": {"description": "History cleared"}}}
            },
            "/recap/prefs": {"put": {"operationId": "updateRecapPreferences", "summary": "Update local recap preferences", "responses": {"200": {"description": "Updated preferences"}}}},
            "/recap/shown": {"post": {"operationId": "markRecapWeekShown", "summary": "Mark a week reviewed", "responses": {"200": {"description": "Whether the week was newly marked"}}}}
        }),
        schemas: json!({}),
    },
};

pub(crate) struct LocalRecap {
    dir: PathBuf,
    recorder: Option<Recorder>,
    dirty: bool,
}

impl LocalRecap {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(super::FEATURES_DIR).join("recap"),
            recorder: None,
            dirty: false,
        }
    }

    fn recorder(&mut self) -> io::Result<&mut Recorder> {
        if self.recorder.is_none() {
            let path = self.dir.join(FILE);
            let mut history = match File::open(&path) {
                Ok(file) => {
                    let mut data = Vec::new();
                    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
                    match serde_json::from_slice::<History>(&data) {
                        Ok(history)
                            if data.len() as u64 <= MAX_FILE_BYTES
                                && history.schema_version == SCHEMA_VERSION =>
                        {
                            history
                        }
                        _ => {
                            let backup = self
                                .dir
                                .join(format!("{CORRUPT_PREFIX}{}", uuid::Uuid::new_v4()));
                            fs::rename(path, backup)?;
                            History::default()
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => History::default(),
                Err(error) => return Err(error),
            };
            self.dirty = history.clean_names() | history.prune(Utc::now().timestamp());
            self.recorder = Some(Recorder::new(history));
        }
        Ok(self.recorder.as_mut().expect("recorder was loaded"))
    }

    fn save(&mut self) -> io::Result<()> {
        if self.dirty {
            let bytes = serde_json::to_vec(self.recorder()?.history()).map_err(io::Error::other)?;
            fsx::create_private_dir(&self.dir)?;
            fsx::write_private(&self.dir.join(FILE), &bytes)?;
            self.dirty = false;
        }
        Ok(())
    }

    fn remove_backups(&self) -> io::Result<()> {
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(CORRUPT_PREFIX)
                && entry.file_type()?.is_file()
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

fn project_folder(path: &Path) -> Cow<'_, Path> {
    // A linked Git worktree points into <root>/.git/worktrees/<name>.
    // Read at most a small pointer, never run Git or retain the path.
    let Ok(file) = File::open(path.join(".git")) else {
        return Cow::Borrowed(path);
    };
    let mut pointer = String::new();
    if file.take(4096).read_to_string(&mut pointer).is_err() {
        return Cow::Borrowed(path);
    }
    let Some(target) = pointer.trim().strip_prefix("gitdir: ") else {
        return Cow::Borrowed(path);
    };
    let target = Path::new(target);
    if !target.is_absolute() {
        return Cow::Borrowed(path);
    }
    let Some(worktrees) = target.parent().filter(|p| p.ends_with("worktrees")) else {
        return Cow::Borrowed(path);
    };
    worktrees
        .parent()
        .filter(|p| p.ends_with(".git"))
        .and_then(Path::parent)
        .map(|root| Cow::Owned(root.to_path_buf()))
        .unwrap_or(Cow::Borrowed(path))
}

pub(crate) fn record(supervisor: &Supervisor, id: &SessionId, events: &[Event]) {
    if !events.iter().any(|event| Capture::relevant(&event.payload)) {
        return;
    }
    let origin = if events
        .iter()
        .any(|event| matches!(event.payload, EventPayload::TurnStarted { .. }))
    {
        supervisor.session(id).ok().map(|session| {
            let project = session
                .workspace
                .as_deref()
                .map(project_folder)
                .unwrap_or_default();
            Origin::new(&session.harness, &project.to_string_lossy())
        })
    } else {
        None
    };
    let now = Utc::now().timestamp();
    let mut local = lock_recovering(&supervisor.recap);
    let Ok(recorder) = local.recorder() else {
        return;
    };
    let mut changed = false;
    for event in events {
        if let Some(capture) = Capture::new(now, &event.payload) {
            changed |= recorder.observe(*id, capture, || origin.clone());
        }
    }
    if changed {
        recorder.prune(now);
    }
    local.dirty |= changed;
    if let Err(error) = local.save() {
        eprintln!("openremote-daemon: could not save local recap counts: {error}");
    }
}

fn io_error(error: io::Error) -> StatusCode {
    eprintln!("openremote-daemon: could not access local recap counts: {error}");
    StatusCode::INTERNAL_SERVER_ERROR
}

#[derive(Deserialize)]
struct HistoryQuery {
    since: Option<String>,
}

async fn history(
    State(app): State<Arc<App>>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<HistoryView>, StatusCode> {
    let since = query.since.and_then(|s| s.parse().ok()).unwrap_or(i64::MIN);
    let mut local = lock_recovering(&app.supervisor.recap);
    let recorder = local.recorder().map_err(io_error)?;
    let now = Utc::now().timestamp();
    let changed = recorder.close_stale(now) | recorder.prune(now);
    let view = recorder.history().view(since);
    local.dirty |= changed;
    local.save().map_err(io_error)?;
    Ok(Json(view))
}

#[derive(Deserialize)]
struct PreferencePatch {
    enabled: Option<bool>,
    hide_projects: Option<bool>,
}

async fn prefs(
    State(app): State<Arc<App>>,
    Json(patch): Json<PreferencePatch>,
) -> Result<Json<openremote_recap::Prefs>, StatusCode> {
    let mut local = lock_recovering(&app.supervisor.recap);
    let recorder = local.recorder().map_err(io_error)?;
    let changed = recorder.patch_prefs(patch.enabled, patch.hide_projects);
    let prefs = recorder.history().prefs.clone();
    local.dirty |= changed;
    local.save().map_err(io_error)?;
    drop(local);
    if changed {
        app.notify_data_changed("recap.prefs", None);
    }
    Ok(Json(prefs))
}

#[derive(Deserialize)]
struct Week {
    week: String,
}

async fn shown(
    State(app): State<Arc<App>>,
    Json(week): Json<Week>,
) -> Result<Json<Value>, StatusCode> {
    if !openremote_recap::is_week_key(&week.week)
        || NaiveDate::parse_from_str(&week.week, "%Y-%m-%d").is_err()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut local = lock_recovering(&app.supervisor.recap);
    let marked = local.recorder().map_err(io_error)?.mark_shown(&week.week);
    local.dirty |= marked;
    local.save().map_err(io_error)?;
    Ok(Json(json!({"marked": marked})))
}

async fn clear(State(app): State<Arc<App>>) -> Result<StatusCode, StatusCode> {
    let mut local = lock_recovering(&app.supervisor.recap);
    local.recorder().map_err(io_error)?.clear();
    local.dirty = true;
    local.save().map_err(io_error)?;
    local.remove_backups().map_err(io_error)?;
    drop(local);
    app.notify_data_changed("recap.history", None);
    Ok(StatusCode::NO_CONTENT)
}
