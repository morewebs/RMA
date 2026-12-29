//! What may take long: a copy of a large folder, a move to another disk. It
//! goes on when the console that asked is gone, and is asked about by its id.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use openremote_machine::manage::{Files, FilesError, Progress};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::app::App;

/// How long an answer waits for the end, so that most changes need only one.
const WAIT: Duration = Duration::from_millis(800);
/// How long the result of one can be asked for.
const KEPT: Duration = Duration::from_secs(10 * 60);

type Outcome = Result<Value, (StatusCode, Value)>;

#[derive(Clone)]
struct Work {
    progress: Arc<Progress>,
    ended: watch::Receiver<Option<(Instant, Outcome)>>,
}

#[derive(Default)]
pub(super) struct Works(Mutex<HashMap<String, Work>>);

impl Works {
    fn add(&self, id: &str, work: Work) {
        let mut works = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        works.retain(|_, work| match &*work.ended.borrow() {
            Some((at, _)) => at.elapsed() < KEPT,
            None => work.ended.has_changed().is_ok(),
        });
        works.insert(id.to_string(), work);
    }

    fn get(&self, id: &str) -> Option<Work> {
        let works = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        works.get(id).cloned()
    }
}

/// Starts one, and answers with its end or, when that takes longer, its id.
pub(super) async fn start(
    app: &App,
    act: impl FnOnce(&Files, &Progress) -> Result<Value, FilesError> + Send + 'static,
) -> Response {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let (tell, ended) = watch::channel(None);
    let work = Work {
        progress: Arc::default(),
        ended,
    };
    app.file_manager.works.add(&id, work.clone());
    let files = app.file_manager.files.clone();
    let progress = Arc::clone(&work.progress);
    tokio::task::spawn_blocking(move || {
        let outcome = act(&files, &progress).map_err(|e| super::refusal(&e));
        tell.send_replace(Some((Instant::now(), outcome)));
    });
    view(&id, work).await
}

pub(super) async fn look(app: &App, id: &str) -> Response {
    match app.file_manager.works.get(id) {
        Some(work) => view(id, work).await,
        None => unknown(),
    }
}

pub(super) fn stop(app: &App, id: &str) -> Response {
    match app.file_manager.works.get(id) {
        Some(work) => {
            work.progress.stop();
            Json(json!({"ok": true})).into_response()
        }
        None => unknown(),
    }
}

fn unknown() -> Response {
    let (status, body) = super::refusal(&FilesError::Missing("This".into()));
    (status, Json(body)).into_response()
}

async fn view(id: &str, mut work: Work) -> Response {
    let ended = tokio::time::timeout(WAIT, work.ended.wait_for(Option::is_some)).await;
    let outcome = match ended {
        Ok(Ok(ended)) => ended.as_ref().map(|(_, outcome)| outcome.clone()),
        // It ended without a word.
        Ok(Err(_)) => return super::crashed(),
        Err(_) => None,
    };
    use std::sync::atomic::Ordering::Relaxed;
    let mut body = json!({
        "work": id,
        "done": outcome.is_some(),
        "files": work.progress.files.load(Relaxed),
        "bytes": work.progress.bytes.load(Relaxed),
    });
    match outcome {
        None => (StatusCode::ACCEPTED, Json(body)).into_response(),
        Some(Ok(result)) => {
            if let (Value::Object(body), Value::Object(result)) = (&mut body, result) {
                body.extend(result);
            }
            Json(body).into_response()
        }
        Some(Err((status, body))) => (status, Json(body)).into_response(),
    }
}
