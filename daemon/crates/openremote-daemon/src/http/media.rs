//! What a chat shows besides words: the `show` tool's answer, a file of the
//! chat's folder read for its preview, and what a link's page says it is.

use openremote_core::{MediaRef, Session, Shown};

use super::*;

#[derive(Deserialize, Default)]
#[serde(default)]
struct ShowArguments {
    path: Option<String>,
    url: Option<String>,
    artifact: Option<String>,
    screenshot: bool,
    caption: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ShowBody {
    #[serde(default)]
    arguments: Value,
}

const CAPTION_CHARS: usize = 300;

/// The agent's `show`: keep what it names and hand back a mark. The card is
/// drawn when the App reports this call's answer with the mark in it.
pub(super) async fn show(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<ShowBody>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&chat) {
        Ok(session) => session,
        Err(e) => return supervisor_error(e),
    };
    let (text, failed) = match what_to_show(&app, session, body.arguments).await {
        Ok(shown) => {
            let mark = app.supervisor.shown().mark(chat, shown);
            (format!("The user sees it in the chat. ({mark})"), false)
        }
        Err(why) => (why, true),
    };
    Json(json!({"content": [{"type": "text", "text": text}], "isError": failed})).into_response()
}

async fn what_to_show(app: &App, session: Session, arguments: Value) -> Result<Shown, String> {
    let asked: ShowArguments = serde_json::from_value(arguments)
        .map_err(|_| "show takes path, url, artifact or screenshot, and caption.".to_string())?;
    let given = |value: Option<String>| value.filter(|v| !v.trim().is_empty());
    let caption = given(asked.caption).map(|c| c.trim().chars().take(CAPTION_CHARS).collect());
    let chat = session.id;
    match (
        given(asked.path),
        given(asked.url),
        given(asked.artifact),
        asked.screenshot,
    ) {
        (Some(path), None, None, false) => {
            let blobs = app.supervisor.blobs();
            let roots = app.supervisor.places_of(&session);
            let media = tokio::task::spawn_blocking(move || {
                let found = crate::media::to_show(&path, session.workspace.as_deref(), &roots)?;
                crate::media::keep(&blobs, chat, &found, caption, Some(path))
                    .map_err(|e| format!("The file could not be kept: {e}"))
            })
            .await
            .map_err(|e| e.to_string())??;
            Ok(Shown::Media { media })
        }
        (None, Some(url), None, false) => {
            let web = reqwest::Url::parse(url.trim())
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
                .ok_or("url takes an http or https address. For a file, use path.")?;
            Ok(Shown::Link {
                url: web.to_string(),
                caption,
            })
        }
        (None, None, Some(artifact), false) => {
            let bundle = app
                .bots
                .artifacts
                .get(artifact.trim())
                .ok()
                .filter(|found| belongs_to(&found.meta, &session))
                .ok_or("This chat has no artifact with that id.")?;
            Ok(artifact_card(&bundle.meta, caption))
        }
        (None, None, None, true) => {
            let picture = app.supervisor.shown().last_picture(&chat).ok_or(
                "No tool has answered with a picture in this chat yet. Take a screenshot first, or give a path.",
            )?;
            let blobs = app.supervisor.blobs();
            let sha = picture.blob.clone();
            let size = tokio::task::spawn_blocking(move || blobs.get_part(&sha, 0, 0))
                .await
                .map_err(|e| e.to_string())?
                .ok()
                .flatten()
                .map(|(_, _, size)| size)
                .ok_or("That picture is no longer kept.")?;
            Ok(Shown::Media {
                media: MediaRef {
                    name: format!(
                        "screenshot.{}",
                        openremote_core::blobs::extension(&picture.mime)
                    ),
                    blob: picture.blob,
                    mime: picture.mime,
                    size,
                    caption,
                    source: None,
                },
            })
        }
        _ => Err("Give show exactly one of path, url, artifact or screenshot.".into()),
    }
}

/// Whether an artifact is this chat's to show: made in it, or by its bot.
fn belongs_to(meta: &openremote_bots::ArtifactMeta, session: &Session) -> bool {
    meta.session_id.as_deref() == Some(session.id.to_string().as_str())
        || (meta.bot_id.is_some() && meta.bot_id == session.bot_id)
}

pub(super) fn artifact_card(
    meta: &openremote_bots::ArtifactMeta,
    caption: Option<String>,
) -> Shown {
    Shown::Artifact {
        id: meta.id.clone(),
        version: Some(u64::from(meta.current_version)),
        title: meta.title.clone(),
        kind: meta.kind.as_str().to_string(),
        caption,
    }
}

#[derive(Deserialize)]
pub(super) struct FileQuery {
    path: String,
}

/// A file of the chat's folder, for the preview a reply's link opens. The
/// folder's own files only, and never one that keeps secrets.
pub(super) async fn session_file(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<FileQuery>,
) -> Response {
    let Some(chat) = SessionId::parse(&id) else {
        return error(StatusCode::NOT_FOUND, "no such chat");
    };
    let session = match app.supervisor.session(&chat) {
        Ok(session) => session,
        Err(e) => return supervisor_error(e),
    };
    // Another device's folder is not looked for on this disk.
    if !crate::supervisor::lock_recovering(&app.store).executes_here(&session) {
        return error(StatusCode::CONFLICT, "This chat runs on another device.");
    }
    let Some(workspace) = session.workspace else {
        return error(StatusCode::NOT_FOUND, "This chat has no folder.");
    };
    let read = tokio::task::spawn_blocking(move || {
        let roots = [workspace.clone()];
        let path = crate::media::within(&query.path, Some(&workspace), &roots)?;
        crate::media::read_document(&path)
    })
    .await;
    match read {
        Ok(Ok(found)) => bytes_of(found.mime, found.bytes, "private, no-store"),
        Ok(Err(why)) => error(StatusCode::NOT_FOUND, &why),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

#[derive(Deserialize)]
pub(super) struct LinkQuery {
    url: String,
}

#[derive(Deserialize)]
pub(super) struct PreviewQuery {
    url: String,
    /// The chat the link stands in.
    chat: Option<String>,
}

/// Asked for by a pointer passing over a link, so a chat whose bot has no
/// internet gets the address back and the site is never asked.
pub(super) async fn link_preview(
    State(app): State<Arc<App>>,
    Query(query): Query<PreviewQuery>,
) -> Response {
    let preview = if app.supervisor.keeps_off_the_web(query.chat.as_deref()) {
        crate::link_preview::Preview::unasked(&query.url)
    } else {
        app.previews.of(&query.url).await
    };
    match preview {
        Ok(preview) => Json(preview).into_response(),
        Err(why) => error(StatusCode::BAD_GATEWAY, &why),
    }
}

/// A picture on the web a reply names, fetched when the user asks for it.
pub(super) async fn link_picture(Query(query): Query<LinkQuery>) -> Response {
    match crate::link_preview::picture(&query.url).await {
        Ok((mime, bytes)) => bytes_of(mime, bytes, "private, max-age=3600"),
        Err(why) => error(StatusCode::BAD_GATEWAY, &why),
    }
}

fn bytes_of(mime: &'static str, bytes: Vec<u8>, cache: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}
