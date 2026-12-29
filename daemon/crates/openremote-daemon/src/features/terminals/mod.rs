//! Terminals: this computer's own shells, for its owner's console and their
//! other devices. The shells are in `openremote_machine::terminal`. Every
//! request here is short, or waits a few seconds at most, so a terminal works
//! wherever a chat does. That one was opened or closed goes into the audit
//! log; what is typed does not.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use openremote_machine::terminal::{Output, Size, Terminal, TerminalError, Terminals, shells};
use serde::Deserialize;
use serde_json::{Value, json};

use super::audit::{self, Origin};
use super::{Mounted, OpenApiPart, Registration};
use crate::app::App;

mod openapi;

/// The longest an answer waits for something new.
const LONGEST: Duration = Duration::from_secs(15);
/// How long the answer to a key waits for what the key does on the screen.
const ECHO: Duration = Duration::from_millis(60);
/// The most output in one answer.
const MOST: usize = 256 * 1024;
/// The most typed, or pasted, in one request.
const TYPED: usize = 256 * 1024;

pub(super) const REGISTRATION: Registration = Registration {
    id: "terminals",
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/machine/terminals", get(list).post(open))
                .route("/machine/terminals/{id}", delete(close))
                .route("/machine/terminals/{id}/output", get(output))
                .route("/machine/terminals/{id}/input", post(input))
                .route("/machine/terminals/{id}/size", put(resize))
                .layer(DefaultBodyLimit::max(TYPED)),
        )
    },
    openapi: || OpenApiPart {
        paths: openapi::paths(),
        schemas: openapi::schemas(),
    },
};

/// How many shells run here, for what would end them.
pub(super) fn running(terminals: &Terminals) -> usize {
    let open = terminals.list();
    open.iter().filter(|view| view.ended.is_none()).count()
}

fn refusal(error: &TerminalError) -> Response {
    let status = match error {
        TerminalError::Gone | TerminalError::NoFolder(_) => StatusCode::NOT_FOUND,
        TerminalError::TooMany => StatusCode::CONFLICT,
        TerminalError::NoShell | TerminalError::Failed(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let body = json!({"error": error.to_string(), "code": error.code()});
    (status, Json(body)).into_response()
}

/// Works with the system's shells away from the async threads.
async fn ask<T: Send + 'static>(
    app: &App,
    act: impl FnOnce(&Terminals) -> Result<T, TerminalError> + Send + 'static,
) -> Result<T, Response> {
    let terminals = app.terminals.clone();
    match tokio::task::spawn_blocking(move || act(&terminals)).await {
        Ok(done) => done.map_err(|e| refusal(&e)),
        Err(_) => Err(crate::http::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "This went wrong in RMA.",
        )),
    }
}

async fn list(State(app): State<Arc<App>>) -> Response {
    let asked = ask(&app, |terminals| {
        Ok(json!({"terminals": terminals.list(), "shells": shells()}))
    });
    match asked.await {
        Ok(list) => Json(list).into_response(),
        Err(refused) => refused,
    }
}

#[derive(Deserialize)]
struct OpenBody {
    /// A whole path. The home folder without it.
    folder: Option<String>,
    /// One of the list's shells. Its first without it.
    shell: Option<String>,
    cols: u16,
    rows: u16,
}

async fn open(State(app): State<Arc<App>>, origin: Origin, Json(body): Json<OpenBody>) -> Response {
    let target = body.folder.clone().unwrap_or_else(|| "~".into());
    let size = Size::sane(body.cols, body.rows);
    let opened = ask(&app, move |terminals| {
        let folder = body.folder.as_deref().unwrap_or("~");
        let terminal = terminals.open(folder, body.shell.as_deref(), size)?;
        Ok(terminal.view())
    })
    .await;
    let outcome = if opened.is_ok() { "allowed" } else { "failed" };
    let device = audit::device(&origin);
    audit::note(
        &app,
        device.as_deref(),
        "terminals",
        "open",
        &target,
        outcome,
    );
    match opened {
        Ok(view) => Json(view).into_response(),
        Err(refused) => refused,
    }
}

async fn close(State(app): State<Arc<App>>, origin: Origin, Path(id): Path<String>) -> Response {
    match ask(&app, move |terminals| terminals.close(&id)).await {
        Ok(closed) => {
            let folder = closed.folder().display().to_string();
            let device = audit::device(&origin);
            audit::note(
                &app,
                device.as_deref(),
                "terminals",
                "close",
                &folder,
                "allowed",
            );
            Json(json!({"ok": true})).into_response()
        }
        Err(refused) => refused,
    }
}

#[derive(Deserialize)]
struct Reading {
    /// The place up to which the console has the output. All there is
    /// without it.
    from: Option<u64>,
    /// The `about` it knows.
    about: Option<u64>,
    #[serde(default)]
    wait_ms: u64,
    most: Option<usize>,
}

/// One line of JSON, then the output as it is. The mesh carries no headers of
/// ours, and as text the bytes would change.
fn drawn(terminal: &Terminal, reading: &Reading, more: Value) -> Response {
    let most = reading.most.unwrap_or(MOST).clamp(1, MOST);
    let Output {
        afresh,
        from,
        next,
        about,
        view,
        bytes,
    } = terminal.read(reading.from, most);
    let mut head = json!({
        "afresh": afresh, "from": from, "next": next, "about": about,
        "title": view.title, "cols": view.size.cols, "rows": view.size.rows,
        "ended": view.ended,
    });
    if let (Value::Object(head), Value::Object(more)) = (&mut head, more) {
        head.extend(more);
    }
    let mut body = head.to_string().into_bytes();
    body.push(b'\n');
    body.extend(bytes);
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

async fn output(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(reading): Query<Reading>,
) -> Response {
    let terminal = match app.terminals.get(&id) {
        Ok(terminal) => terminal,
        Err(e) => return refusal(&e),
    };
    let wait = Duration::from_millis(reading.wait_ms).min(LONGEST);
    if !wait.is_zero() {
        terminal.news(reading.from, reading.about, wait).await;
    }
    drawn(&terminal, &reading, json!({}))
}

#[derive(Deserialize)]
struct Typing {
    /// The console's name for itself, so that two of them do not mix.
    writer: String,
    /// Counts this writer's parts.
    number: u64,
}

async fn input(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(typing): Query<Typing>,
    Query(reading): Query<Reading>,
    bytes: Bytes,
) -> Response {
    let typed = app.terminals.get(&id).and_then(|terminal| {
        terminal.write(&typing.writer, typing.number, bytes.to_vec())?;
        Ok(terminal)
    });
    let terminal = match typed {
        Ok(terminal) => terminal,
        Err(e) => return refusal(&e),
    };
    terminal.news(reading.from, reading.about, ECHO).await;
    let expects = terminal.expects(&typing.writer);
    drawn(&terminal, &reading, json!({"expects": expects}))
}

async fn resize(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(size): Json<SizeBody>,
) -> Response {
    let resized = ask(&app, move |terminals| {
        let terminal = terminals.get(&id)?;
        terminal.resize(Size::sane(size.cols, size.rows));
        Ok(())
    });
    match resized.await {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(refused) => refused,
    }
}

#[derive(Deserialize)]
struct SizeBody {
    cols: u16,
    rows: u16,
}
