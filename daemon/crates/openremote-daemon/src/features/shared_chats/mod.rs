//! Chats shared with a team. Teammates read a chat live from this computer,
//! and may carry on in a chat of their own on theirs.
//!
//! The gateway keeps who shares what with which team and checks every read.
//! This computer keeps its own record too ([`SharedChats`]), and answers only
//! for a chat that is on both ([`host`]), with only what [`transcript`] lets
//! out. Reading a teammate's chat is [`ask`]. Another account never reaches
//! this computer's own routes.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::extract::{DefaultBodyLimit, Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use openremote_cloud::Cloud;
use openremote_cloud::registry::RegistryError;
use openremote_core::{ChatMessage, DeviceId, MessageRole, SessionId, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Notify;
use uuid::Uuid;

use super::{FeatureContext, Mounted, OpenApiPart, Registration};
use crate::app::App;
use crate::http::{error, supervisor_error};
use crate::supervisor::{SharedStart, lock_recovering};

mod ask;
mod host;
mod transcript;

pub(crate) const ID: &str = "shared-chats";
/// What `data_changed` calls a chat that is shared or not any more.
const CHANGED: &str = "shared_chats";
const FILE: &str = "shares.json";
/// What one computer may share, as the gateway counts it, and how many shares
/// it keeps on its record that are over but not yet ended there.
const MAX_SHARES: usize = 100;
/// How long the gateway's list may be older than a share just made.
const FRESH_MS: i64 = 15_000;
/// The largest chat to carry on with. Another device's request fits in 4 MB.
const MAX_START: usize = 4 * 1024 * 1024;

pub(super) const REGISTRATION: Registration = Registration {
    id: ID,
    mount: |_| {
        Mounted::new().app_routes(
            Router::new()
                .route(
                    "/sessions/{id}/share",
                    get(shown).post(share).delete(unshare),
                )
                .route(
                    "/sessions/from-shared",
                    post(from_shared).layer(DefaultBodyLimit::max(MAX_START)),
                )
                .route("/cloud/shared-chats/ask", post(ask::ask)),
        )
    },
    openapi,
};

/// One chat shared with one team.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Share {
    id: Uuid,
    session: SessionId,
    team_id: Uuid,
    #[serde(default)]
    team_name: String,
    /// The device this computer was when it shared the chat. After it joined
    /// another account the share is nobody's.
    device: DeviceId,
    since: i64,
    /// Stopped here, and the gateway has not heard of it yet.
    #[serde(default)]
    ended: bool,
}

impl Share {
    fn view(&self) -> Value {
        json!({"id": self.id, "team_id": self.team_id, "team_name": self.team_name, "since": self.since})
    }
}

/// This computer's own record of what it shares.
pub(crate) struct SharedChats {
    ctx: FeatureContext,
    /// None until it is read.
    shares: Mutex<Option<Vec<Share>>>,
    wake: Notify,
    /// Something is to be ended at the gateway.
    ended: Notify,
    /// One change at a time.
    changing: tokio::sync::Mutex<()>,
}

impl SharedChats {
    pub(crate) fn new(ctx: FeatureContext) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            shares: Mutex::new(None),
            wake: Notify::new(),
            ended: Notify::new(),
            changing: tokio::sync::Mutex::new(()),
        })
    }

    /// Answers teammates while anything is shared.
    pub(crate) fn start(app: &Arc<App>) {
        let host = Arc::new(host::Host {
            shared: Arc::clone(&app.shared_chats),
            cloud: Arc::clone(&app.cloud),
            supervisor: Arc::downgrade(&app.supervisor),
        });
        tokio::spawn(Arc::clone(&host).finish());
        tokio::spawn(host.run());
    }

    fn with<R>(&self, act: impl FnOnce(&mut Vec<Share>) -> R) -> R {
        let mut shares = lock_recovering(&self.shares);
        // A record that cannot be read shares nothing.
        act(shares.get_or_insert_with(|| {
            let raw = self.ctx.read(FILE).ok().flatten().unwrap_or_default();
            serde_json::from_slice(&raw).unwrap_or_default()
        }))
    }

    /// Changes the record. What cannot be written is not changed.
    fn change(&self, act: impl FnOnce(&mut Vec<Share>)) -> std::io::Result<()> {
        self.with(|shares| {
            let mut next = shares.clone();
            act(&mut next);
            let raw = serde_json::to_vec(&next).map_err(std::io::Error::other)?;
            self.ctx.write_private(FILE, &raw)?;
            *shares = next;
            Ok(())
        })
    }

    /// As [`Self::change`], for an ending: it holds even when the disk is full.
    fn change_now(&self, act: impl Fn(&mut Vec<Share>)) {
        if let Err(err) = self.change(&act) {
            eprintln!("shared chats: {err}");
            self.with(|shares| act(shares));
        }
        self.wake.notify_one();
        self.ended.notify_one();
        self.ctx.notify_data_changed(CHANGED, None);
    }

    /// What this computer shares as `me`.
    fn open(&self, me: Option<DeviceId>) -> Vec<Share> {
        self.with(|shares| {
            shares
                .iter()
                .filter(|share| !share.ended && Some(share.device) == me)
                .cloned()
                .collect()
        })
    }

    /// Stops sharing the chat. From here on nobody reads it, whether or not
    /// the gateway can be told now.
    fn end(&self, session: SessionId) {
        self.change_now(|shares| {
            for share in shares.iter_mut().filter(|share| share.session == session) {
                share.ended = true;
            }
        });
    }

    /// The gateway's list decides what is still shared: an owner stopped it,
    /// or this person left the team. A share it names and this computer does
    /// not know is ended there.
    fn reconcile(&self, me: Option<DeviceId>, listed: &HashSet<Uuid>) {
        // A share being made may be on the gateway's list and not yet on this
        // one. This is asked again every few seconds.
        let Ok(_one) = self.changing.try_lock() else {
            return;
        };
        let now = now_ms();
        let gone = |share: &Share| {
            Some(share.device) == me
                && !listed.contains(&share.id)
                && (share.since + FRESH_MS < now || share.ended)
        };
        let (any, unknown) = self.with(|shares| {
            let ended = shares.iter().filter(|share| share.ended).count();
            let unknown: Vec<Uuid> = listed
                .iter()
                .filter(|id| shares.iter().all(|share| share.id != **id))
                .take(MAX_SHARES.saturating_sub(ended))
                .copied()
                .collect();
            (shares.iter().any(gone), unknown)
        });
        let Some(device) = me.filter(|_| any || !unknown.is_empty()) else {
            return;
        };
        self.change_now(|shares| {
            shares.retain(|share| !gone(share));
            shares.extend(unknown.iter().map(|id| Share {
                id: *id,
                session: SessionId::new(),
                team_id: Uuid::nil(),
                team_name: String::new(),
                device,
                since: now,
                ended: true,
            }));
        });
    }

    /// Tells the gateway of the shares that ended here.
    async fn finish_ended(&self, cloud: &Cloud) {
        let ended: Vec<Share> =
            self.with(|shares| shares.iter().filter(|share| share.ended).cloned().collect());
        if ended.is_empty() {
            return;
        }
        let me = cloud.device_id();
        let Some(credential) = cloud.device_credential() else {
            return;
        };
        let mut done = Vec::new();
        for share in ended {
            // Another device's share went with that device.
            let told = Some(share.device) != me
                || cloud
                    .registry()
                    .stop_sharing(&credential, &share.id.to_string())
                    .await
                    .is_ok();
            if told {
                done.push(share.id);
            }
        }
        if done.is_empty() {
            return;
        }
        if let Err(err) = self.change(|shares| shares.retain(|share| !done.contains(&share.id))) {
            eprintln!("shared chats: {err}");
        }
    }
}

fn refusal(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": message, "code": code}))).into_response()
}

fn parse(id: &str) -> Result<SessionId, Box<Response>> {
    SessionId::parse(id).ok_or_else(|| Box::new(error(StatusCode::BAD_REQUEST, "bad session id")))
}

/// `GET /sessions/{id}/share`: the team this chat is shared with, if any.
async fn shown(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let id = match parse(&id) {
        Ok(id) => id,
        Err(refused) => return *refused,
    };
    let shares = app.shared_chats.open(app.cloud.device_id());
    let share = shares.iter().find(|share| share.session == id);
    Json(json!({"share": share.map(Share::view)})).into_response()
}

#[derive(Deserialize)]
struct ShareBody {
    team_id: Uuid,
}

/// `POST /sessions/{id}/share`: lets a team read this chat. A chat is shared
/// with one team at a time, so another team's share of it ends.
async fn share(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<ShareBody>,
) -> Response {
    let id = match parse(&id) {
        Ok(id) => id,
        Err(refused) => return *refused,
    };
    let session = match app.supervisor.session(&id) {
        Ok(session) => session,
        Err(err) => return supervisor_error(err),
    };
    if !lock_recovering(&app.store).executes_here(&session) {
        return refusal(
            StatusCode::CONFLICT,
            "elsewhere",
            "This chat runs on another computer. Share it from there.",
        );
    }
    let (Some(device), Some(credential)) = (app.cloud.device_id(), app.cloud.device_credential())
    else {
        return refusal(
            StatusCode::CONFLICT,
            "signed_out",
            "Sign in to RMA Cloud on this computer to share chats.",
        );
    };
    let shared = &app.shared_chats;
    let _one = shared.changing.lock().await;
    let open = shared.open(Some(device));
    let before = open.iter().find(|share| share.session == id);
    if let Some(same) = before.filter(|share| share.team_id == body.team_id) {
        return Json(json!({"share": same.view()})).into_response();
    }
    let new = Uuid::new_v4();
    let title = session.title.as_deref().unwrap_or("New chat");
    let made = app
        .cloud
        .registry()
        .share_chat(
            &credential,
            &new.to_string(),
            &json!({"team_id": body.team_id, "title": title, "app": session.harness}),
        )
        .await;
    let made = match made {
        Ok(made) => made,
        Err(RegistryError::Refused {
            status,
            code,
            message,
        }) => {
            return refusal(
                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
                &code,
                &message,
            );
        }
        Err(err) => return refusal(StatusCode::BAD_GATEWAY, "unreachable", &err.to_string()),
    };
    let share = Share {
        id: new,
        session: id,
        team_id: body.team_id,
        team_name: made["team_name"].as_str().unwrap_or_default().to_string(),
        device,
        since: now_ms(),
        ended: false,
    };
    let kept = shared.change(|shares| {
        for other in shares.iter_mut().filter(|other| other.session == id) {
            other.ended = true;
        }
        shares.push(share.clone());
    });
    if let Err(err) = kept {
        // Not on this computer's record, so nobody could read it.
        let _ = app
            .cloud
            .registry()
            .stop_sharing(&credential, &new.to_string())
            .await;
        return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string());
    }
    shared.wake.notify_one();
    shared.ended.notify_one();
    shared.ctx.notify_data_changed(CHANGED, None);
    (StatusCode::CREATED, Json(json!({"share": share.view()}))).into_response()
}

/// `DELETE /sessions/{id}/share`: stops sharing at once.
async fn unshare(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let id = match parse(&id) {
        Ok(id) => id,
        Err(refused) => return *refused,
    };
    let shared = &app.shared_chats;
    let _one = shared.changing.lock().await;
    let open = shared.open(app.cloud.device_id());
    if open.iter().any(|share| share.session == id) {
        // The gateway is told right after, or once it can be reached.
        shared.end(id);
    }
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
struct Said {
    role: MessageRole,
    text: String,
}

#[derive(Deserialize)]
struct FromShared {
    harness: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    permission_mode: Option<String>,
    #[serde(default)]
    fast: bool,
    /// Sync the chat to the person's other devices.
    #[serde(default)]
    synced: bool,
    #[serde(default)]
    title: Option<String>,
    /// The email of the teammate whose chat it was.
    #[serde(default)]
    from: Option<String>,
    messages: Vec<Said>,
}

/// `POST /sessions/from-shared`: a new chat here that starts with what a
/// teammate's chat said. It runs nothing: the person's next message starts
/// the App, with their own sign-in, and carries the messages as context.
async fn from_shared(
    State(app): State<Arc<App>>,
    peer: Option<Extension<crate::host::PeerOrigin>>,
    Json(body): Json<FromShared>,
) -> Response {
    if openremote_cloud::config::is_phone(&app.cloud.config().platform) {
        return error(
            StatusCode::CONFLICT,
            "a phone can't run chats - continue this one on one of your computers",
        );
    }
    let messages: Vec<Said> = body
        .messages
        .into_iter()
        .filter(|said| !said.text.trim().is_empty())
        .collect();
    if messages.is_empty() {
        return error(StatusCode::BAD_REQUEST, "there is nothing to continue yet");
    }
    let executor = if body.synced || peer.is_some() {
        let Some(me) = app.cloud.device_id() else {
            return error(StatusCode::CONFLICT, "sign in to RMA Cloud to sync chats");
        };
        Some(me)
    } else {
        None
    };
    let mut turn = 0;
    let messages = messages
        .into_iter()
        .enumerate()
        .map(|(at, said)| {
            if at > 0 && said.role == MessageRole::User {
                turn += 1;
            }
            ChatMessage {
                id: format!("shared-{at}"),
                turn,
                role: said.role,
                text: said.text,
                origin: None,
                images: Vec::new(),
                media: Vec::new(),
            }
        })
        .collect();
    let clean = |text: Option<String>, most: usize| {
        let text: String = text?
            .chars()
            .filter(|c| !c.is_control())
            .take(most)
            .collect();
        Some(text.trim().to_string()).filter(|text| !text.is_empty())
    };
    let note = clean(body.from, 254).map_or_else(
        || "Continued from a chat shared with your team.".to_string(),
        |who| format!("Continued from a chat {who} shared with your team."),
    );
    let started = app.supervisor.start_from_shared(SharedStart {
        harness: body.harness,
        model: body.model,
        effort: body.effort,
        permission_mode: body.permission_mode,
        fast: body.fast,
        executor,
        title: clean(body.title, 200),
        messages,
        note,
    });
    match started {
        Ok(session) => (StatusCode::CREATED, Json(session)).into_response(),
        Err(err) => supervisor_error(err),
    }
}

fn openapi() -> OpenApiPart {
    let id = json!([{
        "name": "id", "in": "path", "required": true,
        "description": "Session UUID", "schema": {"type": "string"}
    }]);
    let answer = |what: &str| json!({"description": what, "content": {"application/json": {"schema": {"$ref": "#/components/schemas/ChatShare"}}}});
    let body = |schema: Value| json!({"required": true, "content": {"application/json": {"schema": schema}}});
    let text = || json!({"type": "string"});
    let maybe = || json!({"type": ["string", "null"]});
    OpenApiPart {
        paths: json!({
            "/sessions/{id}/share": {
                "parameters": id,
                "get": {
                    "operationId": "getSessionShare",
                    "summary": "The team a chat is shared with, if any",
                    "responses": {"200": answer("The share, or null")}
                },
                "post": {
                    "operationId": "shareSession",
                    "summary": "Let a team read a chat that runs here",
                    "requestBody": body(json!({"type": "object", "required": ["team_id"], "properties": {"team_id": text()}})),
                    "responses": {"200": answer("Shared with that team already"), "201": answer("The share")}
                },
                "delete": {
                    "operationId": "unshareSession",
                    "summary": "Stop sharing a chat",
                    "responses": {"204": {"description": "Not shared"}}
                }
            },
            "/sessions/from-shared": {
                "post": {
                    "operationId": "startFromSharedChat",
                    "summary": "Start a chat here with the messages of a teammate's shared chat",
                    "requestBody": body(json!({
                        "type": "object", "required": ["harness", "messages"],
                        "properties": {
                            "harness": text(), "model": maybe(), "effort": maybe(), "permission_mode": maybe(),
                            "fast": {"type": "boolean"}, "synced": {"type": "boolean"}, "title": maybe(), "from": maybe(),
                            "messages": {"type": "array", "items": {
                                "type": "object", "required": ["role", "text"],
                                "properties": {"role": {"type": "string", "enum": ["user", "assistant"]}, "text": text()}
                            }}
                        }
                    })),
                    "responses": {"201": {"description": "The new chat, stopped", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Session"}}}}}
                }
            },
            "/cloud/shared-chats/ask": {
                "post": {
                    "operationId": "askSharedChat",
                    "summary": "Read a chat a teammate shares, end to end encrypted with their computer",
                    "requestBody": body(json!({
                        "type": "object", "required": ["team", "share", "key", "question"],
                        "properties": {"team": text(), "share": text(), "key": text(), "question": {"type": "object"}}
                    })),
                    "responses": {"200": {"description": "The sharing computer's answer", "content": {"application/json": {"schema": {"type": "object"}}}}}
                }
            }
        }),
        schemas: json!({
            "ChatShare": {
                "type": "object", "required": ["share"],
                "properties": {"share": {
                    "type": ["object", "null"],
                    "properties": {"id": text(), "team_id": text(), "team_name": text(), "since": {"type": "integer"}}
                }}
            }
        }),
    }
}
