//! The web address that starts a routine.
//!
//! It is on this computer alone (127.0.0.1), on a port of its own that stays
//! the same after a restart, and only while a routine waits for it. The
//! address carries 32 random bytes; a caller that signs what it sends is held
//! to its signature too.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use openremote_bots::{EventKind, Happening, Routine, now_ms, sha256_hex, webhook_prompt_text};
use openremote_core::same_secret;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use serde_json::json;
use tokio::net::TcpListener;

use super::BotsState;
use super::webhook::{WebhookVerifyConfig, verify_raw_body, verify_timestamped};

const MAX_CALL_BYTES: usize = 256 * 1024;
/// A longer body is also saved where the bot can read all of it.
const SAVE_FROM_BYTES: usize = 2_000;

fn key_ref(routine_id: &str) -> String {
    format!("rma/routine-address/{routine_id}")
}

/// The secret of a routine's address, made the first time or when `new`.
fn key_of(state: &BotsState, routine_id: &str, new: bool) -> Result<String, String> {
    let name = key_ref(routine_id);
    let kept = state.secrets.get_secret(&name).map_err(|e| e.to_string())?;
    if let Some(key) = kept.filter(|_| !new) {
        return Ok(key);
    }
    let mut raw = [0u8; 32];
    SystemRandom::new()
        .fill(&mut raw)
        .map_err(|_| "no random numbers".to_string())?;
    let key = URL_SAFE_NO_PAD.encode(raw);
    state
        .secrets
        .set_secret(&name, &key)
        .map_err(|e| e.to_string())?;
    state.redactor.register(&key);
    Ok(key)
}

pub(super) fn forget_key(state: &BotsState, routine_id: &str) {
    let _ = state.secrets.delete_secret(&key_ref(routine_id));
}

/// The port of all such addresses, picked once.
async fn port_of(state: &BotsState) -> Result<u16, String> {
    let kept = state.events.store.port().map_err(|e| e.to_string())?;
    if let Some(port) = kept {
        return Ok(port);
    }
    let free = async {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        state.events.store.set_port(port)?;
        Ok::<_, std::io::Error>(port)
    };
    free.await.map_err(|e| e.to_string())
}

/// The address itself, secret included: for the owner, on this computer.
pub(super) async fn url_of(
    state: &BotsState,
    routine_id: &str,
    new: bool,
) -> Result<String, String> {
    let port = port_of(state).await?;
    let key = key_of(state, routine_id, new)?;
    Ok(format!(
        "http://127.0.0.1:{port}/routines/{routine_id}?key={key}"
    ))
}

/// The open door. It closes when this is dropped.
pub(super) struct Door(tokio::task::JoinHandle<()>);

impl Drop for Door {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Opens the door when a routine waits behind it, and shuts it when none does.
/// An error is why it stays shut, for the panel.
pub(super) async fn tend(
    door: &mut Option<Door>,
    state: &BotsState,
    wanted: bool,
) -> Result<(), String> {
    if !wanted {
        *door = None;
        return Ok(());
    }
    if door.as_ref().is_some_and(|door| !door.0.is_finished()) {
        return Ok(());
    }
    let port = port_of(state).await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|_| {
            format!("Another program uses port {port}, which this address needs. RMA tries again.")
        })?;
    let calls = router(state.clone());
    *door = Some(Door(tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, calls).await {
            eprintln!("warning: the address of routines: {e}");
        }
    })));
    Ok(())
}

fn router(state: BotsState) -> Router {
    Router::new()
        .route("/routines/{id}", post(called))
        .layer(DefaultBodyLimit::max(MAX_CALL_BYTES))
        .with_state(state)
}

#[derive(Deserialize)]
struct Key {
    #[serde(default)]
    key: Option<String>,
}

fn said<'a>(headers: &'a HeaderMap, names: &[&str]) -> Option<&'a str> {
    let found = names.iter().find_map(|name| headers.get(*name));
    found?.to_str().ok().map(str::trim)
}

/// The routine this call may start. Every refusal is the same: a caller
/// learns nothing of which routines there are.
fn admitted(
    state: &BotsState,
    id: &str,
    key: Option<&str>,
    headers: &HeaderMap,
    body: &[u8],
) -> Option<Routine> {
    let bearer = said(headers, &[header::AUTHORIZATION.as_str()])
        .and_then(|value| value.strip_prefix("Bearer "));
    let given = key.or(bearer).unwrap_or_default();
    let kept = state.secrets.get_secret(&key_ref(id)).ok().flatten();
    let known = kept.is_some();
    let key = kept.unwrap_or_else(|| "-".repeat(43));
    if !same_secret(given, &key) || !known {
        return None;
    }
    // Present and wrong is refused, though the key is right.
    let signature = [
        "x-hub-signature-256",
        "x-signature-256",
        "x-openremote-signature",
    ];
    if let Some(name) = signature.iter().find(|name| headers.contains_key(**name)) {
        let signature = said(headers, &[*name])?;
        let signed_at = headers.contains_key("x-openremote-timestamp");
        let good = if signed_at {
            let at = said(headers, &["x-openremote-timestamp"])?.parse().ok()?;
            let config = WebhookVerifyConfig::default();
            let now = now_ms() / 1_000;
            verify_timestamped(key.as_bytes(), signature, at, body, now, config)
        } else {
            verify_raw_body(key.as_bytes(), signature, body)
        };
        good.ok()?;
    }
    let routines = super::events::routines_on(state).ok()?;
    routines.into_iter().find(|r| {
        let event = r.event.as_ref();
        r.id == id && event.is_some_and(|event| event.kind == EventKind::AddressCalled)
    })
}

async fn called(
    State(state): State<BotsState>,
    Path(id): Path<String>,
    Query(query): Query<Key>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(routine) = admitted(&state, &id, query.key.as_deref(), &headers, &body) else {
        let refused = json!({ "error": "This address or its key is not right." });
        return (StatusCode::UNAUTHORIZED, Json(refused)).into_response();
    };
    let now = now_ms();
    let delivery = said(
        &headers,
        &[
            "x-github-delivery",
            "x-openremote-delivery",
            "webhook-id",
            "idempotency-key",
            "x-request-id",
        ],
    );
    let key = match delivery {
        Some(delivery) => format!("call:{}", sha256_hex(delivery.as_bytes())),
        None => format!("body:{}", sha256_hex(&body)),
    };
    let text = String::from_utf8_lossy(&body);
    let mut facts = BTreeMap::new();
    if !text.trim().is_empty() {
        facts.insert("sent".to_string(), webhook_prompt_text(&text));
    }
    if let Some(event) = said(&headers, &["x-github-event", "x-openremote-event"]) {
        facts.insert("event".to_string(), event.chars().take(120).collect());
    }
    if facts.is_empty() {
        facts.insert(
            "sent".to_string(),
            "Nothing but the call itself.".to_string(),
        );
    }
    if body.len() > SAVE_FROM_BYTES {
        let saved = state
            .store
            .save_webhook_body(&routine.bot_id, &key, &text)
            .inspect_err(|e| eprintln!("warning: a call for routine {id} was not saved: {e}"));
        if let Ok(path) = saved {
            facts.insert("all_of_it_is_in".to_string(), path.display().to_string());
        }
    }
    let one = Happening {
        key,
        at_ms: now,
        facts,
        ..Happening::default()
    };
    match super::events::offer(&state, &routine, one, now) {
        Ok(new) => {
            state.events.wake();
            let answer = json!({ "accepted": true, "repeated": !new });
            (StatusCode::ACCEPTED, Json(answer)).into_response()
        }
        Err(e) => {
            eprintln!("warning: a call for routine {id}: {e}");
            let failed = json!({ "error": "RMA could not keep this call. Try again." });
            (StatusCode::INTERNAL_SERVER_ERROR, Json(failed)).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use openremote_bots::{BotConfig, NewEventRoutine, RoutineEvent};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::*;
    use crate::bots::webhook::sign_raw_body;

    fn with_routine() -> (TempDir, BotsState, String) {
        let tmp = TempDir::new().unwrap();
        let state = BotsState::new(tmp.path());
        let bot = BotConfig::new("ops-bot", "Ops", "ops", "claude").unwrap();
        state.store.create_bot(&bot, "# Ops", "").unwrap();
        let routine = state
            .routines
            .create_event_routine(NewEventRoutine {
                bot_id: "ops-bot".into(),
                owner_id: "local".into(),
                name: "Backup".into(),
                instruction: "Look at the backup".into(),
                event: RoutineEvent {
                    kind: EventKind::AddressCalled,
                    repository: None,
                    only_tells: false,
                    until: None,
                },
                enabled: true,
                replaces: None,
            })
            .unwrap();
        (tmp, state, routine.id)
    }

    async fn call(state: &BotsState, path: &str, headers: &[(&str, &str)], body: &str) -> u16 {
        let mut request = Request::post(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let answer = router(state.clone()).oneshot(request).await.unwrap();
        answer.status().as_u16()
    }

    fn waiting(state: &BotsState, id: &str) -> usize {
        state.events.store.with(id, |m| m.waiting()).unwrap()
    }

    #[tokio::test]
    async fn only_the_right_key_and_signature_get_in_and_a_repeat_counts_once() {
        let (_tmp, state, id) = with_routine();
        let url = url_of(&state, &id, false).await.unwrap();
        assert_eq!(url, url_of(&state, &id, false).await.unwrap(), "it stays");
        assert!(url.starts_with("http://127.0.0.1:"));
        let path = url.split_once("/routines/").unwrap().1;
        let path = format!("/routines/{path}");
        let key = path.split_once("key=").unwrap().1.to_string();

        assert_eq!(
            call(&state, &format!("/routines/{id}"), &[], "x").await,
            401
        );
        let wrong = format!("/routines/{id}?key={}", "a".repeat(key.len()));
        assert_eq!(call(&state, &wrong, &[], "x").await, 401);
        let nobody = format!("/routines/rt-none?key={key}");
        assert_eq!(call(&state, &nobody, &[], "x").await, 401);
        let forged = [("x-hub-signature-256", "sha256=00")];
        assert_eq!(call(&state, &path, &forged, "x").await, 401);
        assert_eq!(waiting(&state, &id), 0);

        let signature = sign_raw_body(key.as_bytes(), b"x");
        let signed = [
            ("x-hub-signature-256", &*signature),
            ("x-github-delivery", "d-1"),
        ];
        assert_eq!(call(&state, &path, &signed, "x").await, 202);
        assert_eq!(call(&state, &path, &signed, "x").await, 202);
        assert_eq!(waiting(&state, &id), 1);
        assert_eq!(call(&state, &path, &[], "done").await, 202);
        assert_eq!(call(&state, &path, &[], "done").await, 202);
        assert_eq!(waiting(&state, &id), 2);

        let long = "a".repeat(MAX_CALL_BYTES + 1);
        assert_eq!(call(&state, &path, &[], &long).await, 413);

        // A new address ends the old one.
        let new = url_of(&state, &id, true).await.unwrap();
        assert_ne!(new, url);
        assert_eq!(call(&state, &path, &[], "again").await, 401);
        // So does switching the routine off.
        state.routines.pause_routine(&id).unwrap();
        let path = format!("/routines/{}", new.split_once("/routines/").unwrap().1);
        assert_eq!(call(&state, &path, &[], "again").await, 401);
    }

    #[tokio::test]
    async fn the_door_is_open_only_while_a_routine_waits_behind_it() {
        let (_tmp, state, id) = with_routine();
        let url = url_of(&state, &id, false).await.unwrap();
        let port = state.events.store.port().unwrap().unwrap();
        assert!(url.contains(&format!(":{port}/")));
        let mut door = None;
        tend(&mut door, &state, true).await.unwrap();
        assert!(
            tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
        );
        tend(&mut door, &state, false).await.unwrap();
        assert!(door.is_none());
        assert_eq!(state.events.store.port().unwrap(), Some(port));
    }
}
