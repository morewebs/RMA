//! The file manager: this computer's files, for its owner's console and their
//! other devices. The rules are in `openremote_machine::manage`. What
//! takes long ([`work`]) goes on when nobody waits for it, and every change is
//! written to the audit log.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, Path as AxumPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_bots::{AuditEvent, CredentialKind, InitiatorKind};
use openremote_machine::manage::{Files, FilesError, Gone, PART};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Mounted, OpenApiPart, Registration};
use crate::app::App;
use crate::chat_git::{git_text, parse_porcelain_v2};
use crate::host::PeerOrigin;

mod openapi;
mod work;

pub(super) const REGISTRATION: Registration = Registration {
    id: "files",
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route("/machine/files/places", get(places))
                .route("/machine/files/list", get(list))
                .route("/machine/files/about", get(about))
                .route("/machine/files/read", get(read))
                .route("/machine/files/text", get(text).put(save))
                .route("/machine/files/find", get(find))
                .route("/machine/files/changes", get(changes))
                .route("/machine/files/create", post(create))
                .route("/machine/files/rename", post(rename))
                .route("/machine/files/copy", post(copy))
                .route("/machine/files/move", post(relocate))
                .route("/machine/files/delete", post(delete))
                .route("/machine/files/work/{id}", get(look).delete(stop))
                .route("/machine/files/bin", get(bin).delete(empty_bin))
                .route("/machine/files/bin/{id}/restore", post(restore))
                .route(
                    "/machine/files/upload",
                    get(received).put(receive).delete(drop_upload),
                )
                .layer(DefaultBodyLimit::max(openremote_cloud::rpc::MAX_REQUEST)),
        )
    },
    openapi: || OpenApiPart {
        paths: openapi::paths(),
        schemas: openapi::schemas(),
    },
};

pub(crate) struct FileManager {
    files: Files,
    works: work::Works,
}

impl FileManager {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            files: Files::new(data_dir.to_path_buf(), Vec::new()),
            works: work::Works::default(),
        }
    }
}

fn refusal(error: &FilesError) -> (StatusCode, Value) {
    let status = match error {
        FilesError::Missing(_) => StatusCode::NOT_FOUND,
        FilesError::Exists(_)
        | FilesError::Changed(_)
        | FilesError::NoBin(_)
        | FilesError::Stopped => StatusCode::CONFLICT,
        FilesError::Refused(_) => StatusCode::BAD_REQUEST,
        FilesError::Failed(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        json!({"error": error.to_string(), "code": error.code()}),
    )
}

fn crashed() -> Response {
    crate::http::error(StatusCode::INTERNAL_SERVER_ERROR, "This went wrong in RMA.")
}

fn answer(done: Result<Value, FilesError>) -> Response {
    match done {
        Ok(value) => Json(value).into_response(),
        Err(e) => {
            let (status, body) = refusal(&e);
            (status, Json(body)).into_response()
        }
    }
}

fn to_json(value: impl serde::Serialize) -> Result<Value, FilesError> {
    serde_json::to_value(value).map_err(|e| FilesError::Failed(e.to_string()))
}

/// Asks the disk away from the async threads.
async fn ask(
    app: &App,
    act: impl FnOnce(&Files) -> Result<Value, FilesError> + Send + 'static,
) -> Response {
    let files = app.file_manager.files.clone();
    match tokio::task::spawn_blocking(move || act(&files)).await {
        Ok(done) => answer(done),
        Err(_) => crashed(),
    }
}

/// Who asks: another of the owner's devices, or the console here.
type Origin = Option<Extension<PeerOrigin>>;

/// A change, for the audit log.
struct Change {
    app: Arc<App>,
    action: &'static str,
    target: String,
    device: Option<String>,
}

impl Change {
    fn new(app: &Arc<App>, origin: &Origin, action: &'static str, target: String) -> Self {
        Self {
            app: Arc::clone(app),
            action,
            target,
            device: origin
                .as_ref()
                .map(|Extension(origin)| origin.0.device_id.to_string()),
        }
    }

    fn done<T>(&self, result: &Result<T, FilesError>) {
        let peer = self.device.is_some();
        let _ = self.app.bots.policy.record_audit(&AuditEvent {
            id: format!("aud-{}", uuid::Uuid::new_v4().simple()),
            timestamp_ms: openremote_bots::now_ms(),
            outcome: match result {
                Ok(_) => "allowed",
                Err(FilesError::Refused(_)) => "refused",
                Err(_) => "failed",
            }
            .into(),
            dry_run: false,
            actor_id: self.device.clone().unwrap_or_else(|| "console".into()),
            bot_id: None,
            session_id: None,
            run_id: None,
            initiator_kind: InitiatorKind::Person,
            initiator_id: None,
            credential_kind: if peer {
                CredentialKind::PeerMesh
            } else {
                CredentialKind::Session
            },
            surface: "files".into(),
            action: format!("files.{}", self.action),
            target_summary: self.target.clone(),
            matched_rule_id: None,
        });
    }
}

/// The paths of a change in one line.
fn several(paths: &[PathBuf]) -> String {
    let first = paths
        .first()
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    match paths.len() {
        0 | 1 => first,
        n => format!("{first} and {} more", n - 1),
    }
}

#[derive(Deserialize)]
struct At {
    path: PathBuf,
}

async fn places(State(app): State<Arc<App>>) -> Response {
    ask(&app, |files| Ok(json!({"places": files.places()}))).await
}

async fn list(State(app): State<Arc<App>>, Query(at): Query<At>) -> Response {
    ask(&app, move |files| to_json(files.list(&at.path)?)).await
}

async fn about(State(app): State<Arc<App>>, Query(at): Query<At>) -> Response {
    ask(&app, move |files| to_json(files.about(&at.path)?)).await
}

#[derive(Deserialize)]
struct Part {
    path: PathBuf,
    #[serde(default)]
    from: u64,
    size: Option<usize>,
    modified_ms: Option<u64>,
}

async fn read(State(app): State<Arc<App>>, Query(part): Query<Part>) -> Response {
    let files = app.file_manager.files.clone();
    let read = tokio::task::spawn_blocking(move || {
        files.read(
            &part.path,
            part.from,
            part.size.unwrap_or(PART),
            part.modified_ms,
        )
    });
    match read.await {
        // Never a type a browser would show as a page of RMA's.
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Ok(Err(e)) => answer(Err(e)),
        Err(_) => crashed(),
    }
}

async fn text(State(app): State<Arc<App>>, Query(at): Query<At>) -> Response {
    ask(&app, move |files| to_json(files.text(&at.path)?)).await
}

#[derive(Deserialize)]
struct SaveBody {
    path: PathBuf,
    content: String,
    /// Left out to save over whatever is there.
    stamp: Option<String>,
}

async fn save(State(app): State<Arc<App>>, origin: Origin, Json(body): Json<SaveBody>) -> Response {
    let change = Change::new(&app, &origin, "save", body.path.display().to_string());
    ask(&app, move |files| {
        let saved = files.save(&body.path, &body.content, body.stamp.as_deref());
        change.done(&saved);
        // The console has the text.
        let saved = saved?;
        Ok(json!({
            "path": saved.path, "stamp": saved.stamp,
            "size": saved.size, "modified_ms": saved.modified_ms,
        }))
    })
    .await
}

#[derive(Deserialize)]
struct Find {
    folder: PathBuf,
    query: String,
    /// Lines of text instead of names.
    #[serde(default)]
    text: bool,
}

async fn find(State(app): State<Arc<App>>, Query(find): Query<Find>) -> Response {
    let gone = Gone::default();
    // The next letter typed ends this request, and the search with it.
    let _guard = gone.on_drop();
    let theirs = gone.clone();
    ask(&app, move |files| {
        to_json(if find.text {
            files.find_text(&find.folder, &find.query, &theirs)?
        } else {
            files.find_names(&find.folder, &find.query, &theirs)?
        })
    })
    .await
}

#[derive(Deserialize)]
struct Folder {
    folder: PathBuf,
}

/// What git says of a folder's entries: each changed one's word by its name.
async fn changes(State(app): State<Arc<App>>, Query(at): Query<Folder>) -> Response {
    let files = app.file_manager.files.clone();
    let place = tokio::task::spawn_blocking(move || {
        let folder = files.inside(&at.folder)?;
        // In the form the repository's own folder comes in.
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        let root = openremote_machine::git::root(&folder);
        Ok::<_, FilesError>((root, folder))
    });
    let (root, folder) = match place.await {
        Ok(Ok((Some(root), folder))) => (root, folder),
        Ok(Ok((None, _))) => return Json(json!({"repository": false})).into_response(),
        Ok(Err(e)) => return answer(Err(e)),
        Err(_) => return crashed(),
    };
    let under: Vec<String> = folder
        .strip_prefix(&root)
        .into_iter()
        .flat_map(Path::iter)
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    let raw = git_text(
        &folder,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=normal",
            "--",
            ".",
        ],
    )
    .await;
    let status = match raw {
        Ok(raw) => parse_porcelain_v2(&raw),
        // A folder without marks is still a folder.
        Err(_) => return Json(json!({"repository": false})).into_response(),
    };
    let (all, changes) = marks(
        &under.join("/"),
        status.files.iter().map(|f| (f.path.as_str(), f.change)),
    );
    Json(json!({
        "repository": true, "branch": status.branch, "all": all, "changes": changes,
    }))
    .into_response()
}

/// `files` are paths from the repository's top, `under` is the folder's. The
/// first is a word for the whole folder, when git lists it as one.
fn marks<'a>(
    under: &str,
    files: impl Iterator<Item = (&'a str, &'static str)>,
) -> (Option<&'static str>, serde_json::Map<String, Value>) {
    let mut all = None;
    let mut marks = serde_json::Map::new();
    for (path, change) in files {
        let rest = if under.is_empty() {
            Some(path)
        } else {
            path.strip_prefix(under)
                .and_then(|rest| rest.strip_prefix('/'))
        };
        let inside = |top: &str| format!("{under}/").starts_with(top);
        let Some(rest) = rest.filter(|rest| !rest.is_empty()) else {
            if path.ends_with('/') && inside(path) {
                all = Some(change);
            }
            continue;
        };
        match rest.split_once('/') {
            None => marks.insert(rest.into(), change.into()),
            // A new folder git lists as one, or a folder with changes in it.
            Some((name, "")) => marks.insert(name.into(), change.into()),
            Some((name, _)) => marks.insert(name.into(), "changed".into()),
        };
    }
    (all, marks)
}

#[derive(Deserialize)]
struct CreateBody {
    folder: PathBuf,
    name: String,
    /// `file` or `folder`.
    kind: Kind,
}

#[derive(Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Kind {
    File,
    Folder,
}

async fn create(
    State(app): State<Arc<App>>,
    origin: Origin,
    Json(body): Json<CreateBody>,
) -> Response {
    let target = body.folder.join(&body.name).display().to_string();
    let change = Change::new(&app, &origin, "create", target);
    ask(&app, move |files| {
        let made = files.create(&body.folder, &body.name, body.kind == Kind::Folder);
        change.done(&made);
        Ok(json!({"path": made?}))
    })
    .await
}

#[derive(Deserialize)]
struct RenameBody {
    path: PathBuf,
    name: String,
}

async fn rename(
    State(app): State<Arc<App>>,
    origin: Origin,
    Json(body): Json<RenameBody>,
) -> Response {
    let target = format!("{} to {}", body.path.display(), body.name);
    let change = Change::new(&app, &origin, "rename", target);
    ask(&app, move |files| {
        let renamed = files.rename(&body.path, &body.name);
        change.done(&renamed);
        Ok(json!({"path": renamed?}))
    })
    .await
}

#[derive(Deserialize)]
struct Into {
    paths: Vec<PathBuf>,
    folder: PathBuf,
}

impl Into {
    fn summary(&self) -> String {
        format!("{} to {}", several(&self.paths), self.folder.display())
    }
}

async fn copy(State(app): State<Arc<App>>, origin: Origin, Json(body): Json<Into>) -> Response {
    let change = Change::new(&app, &origin, "copy", body.summary());
    work::start(&app, move |files, progress| {
        let went = files.copy(&body.paths, &body.folder, progress);
        change.done(&went);
        Ok(json!({"paths": went?}))
    })
    .await
}

async fn relocate(State(app): State<Arc<App>>, origin: Origin, Json(body): Json<Into>) -> Response {
    let change = Change::new(&app, &origin, "move", body.summary());
    work::start(&app, move |files, progress| {
        let went = files.relocate(&body.paths, &body.folder, progress);
        change.done(&went);
        Ok(json!({"paths": went?}))
    })
    .await
}

#[derive(Deserialize)]
struct DeleteBody {
    paths: Vec<PathBuf>,
    /// At once, instead of into the bin.
    #[serde(default)]
    for_good: bool,
}

async fn delete(
    State(app): State<Arc<App>>,
    origin: Origin,
    Json(body): Json<DeleteBody>,
) -> Response {
    let action = if body.for_good {
        "delete-for-good"
    } else {
        "delete"
    };
    let change = Change::new(&app, &origin, action, several(&body.paths));
    work::start(&app, move |files, progress| {
        if body.for_good {
            let gone = files.delete_for_good(&body.paths, progress);
            change.done(&gone);
            return gone.map(|()| json!({}));
        }
        let binned = files.delete(&body.paths, progress);
        change.done(&binned);
        Ok(json!({"binned": binned?.view()}))
    })
    .await
}

async fn look(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    work::look(&app, &id).await
}

async fn stop(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    work::stop(&app, &id)
}

async fn bin(State(app): State<Arc<App>>) -> Response {
    ask(&app, |files| {
        let binned: Vec<Value> = files.binned().iter().map(|one| one.view()).collect();
        Ok(json!({"binned": binned}))
    })
    .await
}

async fn empty_bin(State(app): State<Arc<App>>, origin: Origin) -> Response {
    let change = Change::new(&app, &origin, "empty-bin", "the bin".into());
    work::start(&app, move |files, _| {
        files.empty_bin();
        change.done(&Ok(()));
        Ok(json!({}))
    })
    .await
}

async fn restore(
    State(app): State<Arc<App>>,
    origin: Origin,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let change = Change::new(&app, &origin, "restore", "from the bin".into());
    work::start(&app, move |files, progress| {
        let went = files.restore(&id, progress);
        change.done(&went);
        Ok(json!({"paths": went?}))
    })
    .await
}

#[derive(Deserialize)]
struct Upload {
    path: PathBuf,
    id: String,
    #[serde(default)]
    from: u64,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    replace: bool,
}

async fn received(State(app): State<Arc<App>>, Query(upload): Query<Upload>) -> Response {
    ask(&app, move |files| {
        Ok(json!({"received": files.received(&upload.path, &upload.id)?}))
    })
    .await
}

async fn receive(
    State(app): State<Arc<App>>,
    origin: Origin,
    Query(upload): Query<Upload>,
    bytes: Bytes,
) -> Response {
    if bytes.len() > PART {
        let (_, body) = refusal(&FilesError::Refused("This part is too large.".into()));
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(body)).into_response();
    }
    let change = Change::new(&app, &origin, "upload", upload.path.display().to_string());
    ask(&app, move |files| {
        let whole = files.receive(
            &upload.path,
            &upload.id,
            upload.from,
            upload.total,
            upload.replace,
            &bytes,
        );
        if !matches!(whole, Ok(false)) {
            change.done(&whole);
        }
        Ok(json!({"whole": whole?}))
    })
    .await
}

async fn drop_upload(State(app): State<Arc<App>>, Query(upload): Query<Upload>) -> Response {
    ask(&app, move |files| {
        files.drop_upload(&upload.path, &upload.id)?;
        Ok(json!({"ok": true}))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::marks;

    #[test]
    fn a_folder_marks_its_own_entries() {
        let files = [
            ("src/a.ts", "modified"),
            ("src/deep/er/b.ts", "added"),
            ("src/new/", "untracked"),
            ("srcs/c.ts", "modified"),
        ];
        let (all, found) = marks("src", files.into_iter());
        assert_eq!(all, None);
        assert_eq!(
            serde_json::Value::Object(found),
            serde_json::json!({"a.ts": "modified", "deep": "changed", "new": "untracked"})
        );
        let (_, top) = marks("", files.into_iter());
        assert_eq!(top.keys().collect::<Vec<_>>(), ["src", "srcs"]);
    }

    #[test]
    fn a_folder_git_does_not_know_is_new_as_a_whole() {
        let files = [("lib/", "untracked")];
        assert_eq!(marks("lib/deep", files.into_iter()).0, Some("untracked"));
        assert_eq!(marks("lib", files.into_iter()).0, Some("untracked"));
        assert_eq!(marks("library", files.into_iter()).0, None);
    }
}
