//! Local console only. Do not merge these routes into the peer or Guest API.
use super::{App, Arc, AxumPath, Json, Response, State, StatusCode, error, get, supervisor_error};
use crate::chat_search::{self, Place, Source};
use crate::native_chats::{CatalogQuery, NativeHistoryQuery, ReadError};
use crate::supervisor::outside::ContinueWith;
use axum::Router;
use axum::extract::Query;
use axum::http::header;
use axum::response::IntoResponse;
use axum::response::sse::{Event, KeepAlive, Sse};
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::time::{Duration, Instant};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/native-chats", get(catalog))
        .route("/native-chats/sources", axum::routing::put(configure))
        .route("/native-chats/stream", get(stream))
        .route("/native-chats/search", get(search))
        .route("/native-chats/{id}/history", get(history))
        .route("/native-chats/{id}/state", get(standing))
        .route("/native-chats/{id}/settings", get(settings))
        .route(
            "/native-chats/{id}/pictures/{offset}/{number}",
            get(picture),
        )
        .route(
            "/native-chats/{id}/continue",
            axum::routing::post(continue_here),
        )
}

async fn catalog(State(app): State<Arc<App>>, Query(query): Query<CatalogQuery>) -> Response {
    match app.native_chats.snapshot(&query) {
        Ok(mut page) => {
            let chats = {
                let store = crate::supervisor::lock_recovering(&app.store);
                app.native_chats.link_managed(&mut page, &store);
                let here = store.sessions().into_iter();
                here.filter(|s| store.executes_here(s))
                    .map(|s| s.id)
                    .collect::<Vec<_>>()
            };
            // The ledger takes the store's lock itself.
            app.native_chats
                .link_past(&mut page, &chats, app.supervisor.ledger());
            Json(page).into_response()
        }
        Err(err) => read_error(err),
    }
}

#[derive(Deserialize)]
struct SourceChange {
    ids: Vec<String>,
    enabled: bool,
}

async fn configure(State(app): State<Arc<App>>, Json(change): Json<SourceChange>) -> Response {
    let catalog = app.native_chats.clone();
    match tokio::task::spawn_blocking(move || catalog.configure(&change.ids, change.enabled)).await
    {
        Ok(Ok(())) => {
            if !change.enabled {
                app.outside_search.forget();
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(Err(err)) => read_error(err),
        Err(_) => read_error(ReadError::Unavailable),
    }
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

/// How long the logs are read for one search. The next one goes on from there.
const READS_FOR: Duration = Duration::from_secs(5);

/// The messages of the listed chats that match. It answers soon with what is
/// read so far while the reading goes on, since one log can take seconds;
/// `complete` says whether that is everything.
async fn search(State(app): State<Arc<App>>, Query(query): Query<SearchQuery>) -> Response {
    super::forget_words_when_idle(&app);
    let answered = tokio::task::spawn_blocking(move || {
        let logs = app.native_chats.listed(&app.store, app.supervisor.ledger());
        let places: Arc<[Place]> = logs
            .iter()
            .map(|log| Place {
                id: log.id().to_owned(),
                log: Source::Outside(Box::new(log.clone())),
                head: log.size(),
                rewinds: log.began(),
            })
            .collect();
        app.outside_search
            .keep_only(&logs.iter().map(|log| log.id().to_owned()).collect());
        let now = Instant::now();
        let mut unread = app.outside_search.wait(&places, now);
        if unread.waiting > 0 {
            let (reader, behind) = (Arc::clone(&app), Arc::clone(&places));
            std::thread::spawn(move || reader.outside_search.read_behind(&behind, now + READS_FOR));
            unread = app
                .outside_search
                .wait(&places, now + super::SEARCH_READS_FOR);
        }
        let limit = query.limit.unwrap_or(40).clamp(1, 100);
        let found = chat_search::Query::new(&query.q)
            .map(|wanted| {
                let per_chat = chat_search::PER_CHAT;
                app.outside_search.find(&places, &wanted, limit, per_chat)
            })
            .unwrap_or_default();
        let messages: Vec<_> = found
            .hits
            .into_iter()
            .map(|hit| {
                let log = &logs[hit.place];
                json!({
                    "chat_id": log.id(),
                    "message_id": hit.message,
                    "role": hit.role,
                    "at": hit.at.map_or_else(|| json!(log.updated_at()), |at| json!(at)),
                    "rank": hit.rank,
                    "excerpt": hit.excerpt,
                    "title": log.title(),
                    "app": log.app(),
                    "archived": log.archived(),
                })
            })
            .collect();
        json!({
            "query": query.q,
            "messages": messages,
            "found": found.count,
            "chats": logs.len(),
            "unread": unread.waiting,
            "left_out": unread.left_out,
            "complete": unread.waiting == 0 && app.native_chats.all_listed(),
        })
    })
    .await;
    match answered {
        Ok(answer) => Json(answer).into_response(),
        Err(err) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("the search stopped: {err}"),
        ),
    }
}

async fn history(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<NativeHistoryQuery>,
) -> Response {
    match app.native_chats.read_history(id, query).await {
        Ok(page) => Json(page).into_response(),
        Err(err) => read_error(err),
    }
}

/// Whether another program has the chat open, looked up now.
async fn standing(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let found = app
        .native_chats
        .reading(move |chats| chats.standing(&id))
        .await;
    match found {
        Ok(standing) => Json(standing).into_response(),
        Err(err) => read_error(err),
    }
}

/// What the chat last ran with. What its log never says is left out.
async fn settings(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    match app.native_chats.read_settings(id).await {
        Ok(settings) => Json(settings).into_response(),
        Err(err) => read_error(err),
    }
}

async fn picture(
    State(app): State<Arc<App>>,
    AxumPath((id, offset, number)): AxumPath<(String, u64, usize)>,
) -> Response {
    let found = app
        .native_chats
        .reading(move |chats| chats.picture(&id, offset, number))
        .await;
    match found {
        Ok((mime, bytes)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "private, no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => read_error(err),
    }
}

/// Makes the chat one of RMA's, with its history. It starts with the next
/// message, on the App's own conversation or a copy of it.
async fn continue_here(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(with): Json<ContinueWith>,
) -> Response {
    match app.supervisor.continue_outside(id, with).await {
        Ok(session) => Json(session).into_response(),
        Err(err) => supervisor_error(err),
    }
}

async fn stream(State(app): State<Arc<App>>) -> Response {
    let updates = app.native_chats.subscribe();
    let epoch = app.native_chats.epoch().to_owned();
    let stream = futures_util::stream::unfold(
        (updates, epoch, true),
        |(mut updates, epoch, first)| async move {
            if !first && updates.changed().await.is_err() {
                return None;
            }
            let rev = *updates.borrow_and_update();
            let event = Event::default().data(json!({"epoch":epoch, "rev":rev}).to_string());
            Some((Ok::<_, Infallible>(event), (updates, epoch, false)))
        },
    );
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn read_error(err: ReadError) -> Response {
    let (status, message) = match err {
        ReadError::NotFound => (
            StatusCode::NOT_FOUND,
            "This App chat is no longer available here.",
        ),
        ReadError::Changed => (
            StatusCode::CONFLICT,
            "This App history changed. Reload the latest view.",
        ),
        ReadError::Unavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "RMA could not read this App history right now.",
        ),
        ReadError::Invalid => (
            StatusCode::BAD_REQUEST,
            "That App history request is not valid.",
        ),
    };
    error(status, message)
}
