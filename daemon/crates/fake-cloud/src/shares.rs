//! Chats shared with a team, as the gateway carries them: the sharing
//! computer's socket (`GET /shares/host`), the share it makes and ends, and a
//! teammate's sealed question handed to it, with who asks. Who is in a team is
//! what the test says with [`FakeCloud::set_team`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use axum::Json;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::{Device, FakeCloud, error};

enum Out {
    Question(Vec<u8>, oneshot::Sender<Vec<u8>>),
    Shares,
}

#[derive(Clone)]
struct Share {
    team: String,
    account: String,
    device: String,
    title: String,
    app: String,
    working: bool,
    waiting: bool,
    hands: Vec<String>,
}

#[derive(Default)]
struct Inner {
    /// Team id to the accounts in it, and their emails.
    teams: HashMap<String, HashMap<String, String>>,
    /// The gateway from before chats could be handed over.
    old: bool,
    /// The computer the last act went to, and the act as it was sent.
    last_act: Option<(String, Vec<u8>)>,
    shares: HashMap<Uuid, Share>,
    hosts: HashMap<String, (u64, mpsc::UnboundedSender<Out>)>,
}

#[derive(Default)]
pub struct Shares {
    inner: Mutex<Inner>,
    next: AtomicU64,
}

impl Shares {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self, device: &str) {
        if let Some((_, host)) = self.inner().hosts.get(device) {
            let _ = host.send(Out::Shares);
        }
    }
}

impl FakeCloud {
    /// Who is in a team. An account that left takes its shares with it.
    pub fn set_team(&self, team: &str, emails: &[&str]) {
        let people: HashMap<String, String> = emails
            .iter()
            .map(|email| (self.account_id(email), email.to_string()))
            .collect();
        let hosts: Vec<String> = {
            let mut inner = self.shares.inner();
            inner
                .shares
                .retain(|_, share| share.team != team || people.contains_key(&share.account));
            for share in inner.shares.values_mut().filter(|share| share.team == team) {
                share.hands.retain(|hand| people.contains_key(hand));
            }
            inner.teams.insert(team.to_string(), people);
            inner.hosts.keys().cloned().collect()
        };
        for host in hosts {
            self.shares.tell(&host);
        }
    }

    /// From here on this is the gateway from before chats could be handed over.
    pub fn forget_hands(&self) {
        self.shares.inner().old = true;
    }

    /// Hands the last act to its computer once more, as somebody who carries
    /// it could. Whether the computer answered.
    pub async fn repeat_last_act(&self) -> bool {
        let (answer, answered) = oneshot::channel();
        {
            let inner = self.shares.inner();
            let (device, frame) = inner.last_act.clone().expect("an act");
            let (_, host) = inner.hosts.get(&device).expect("its computer");
            let _ = host.send(Out::Question(frame, answer));
        }
        let answered = tokio::time::timeout(Duration::from_secs(30), answered).await;
        matches!(answered, Ok(Ok(bytes)) if !bytes.is_empty())
    }
}

fn named(inner: &Inner, share: &Share) -> Value {
    let emails = &inner.teams[&share.team];
    share
        .hands
        .iter()
        .map(|hand| json!({"account_id": hand, "email": emails[hand]}))
        .collect()
}

fn refused() -> Response {
    error(StatusCode::NOT_FOUND, "share_not_found")
}

pub(crate) async fn list(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(team): Path<String>,
) -> Response {
    let Some(account) = cloud.account_of_token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    };
    let keys: HashMap<String, String> = cloud
        .devices()
        .into_iter()
        .map(|device| (device.id, device.pubkey))
        .collect();
    let inner = cloud.shares.inner();
    if !inner
        .teams
        .get(&team)
        .is_some_and(|t| t.contains_key(&account))
    {
        return error(StatusCode::NOT_FOUND, "team_not_found");
    }
    let shares: Vec<Value> = inner
        .shares
        .iter()
        .filter(|(_, share)| share.team == team)
        .map(|(id, share)| {
            let mut row = json!({
                "id": id, "title": share.title, "app": share.app, "account_id": share.account,
                "device_id": share.device, "key": keys.get(&share.device),
                "mine": share.account == account, "working": share.working,
                "online": inner.hosts.contains_key(&share.device),
            });
            if !inner.old {
                row["hands"] = named(&inner, share);
                row["can_reply"] = json!(share.hands.contains(&account));
                row["waiting"] = json!(share.waiting);
            }
            row
        })
        .collect();
    Json(json!({"shares": shares})).into_response()
}

pub(crate) async fn put(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<Value>,
) -> Response {
    let device = match cloud.device_of(&headers) {
        Ok(device) => device,
        Err(status) => return error(status, "unauthorized"),
    };
    let word = |name: &str| body[name].as_str().unwrap_or_default().to_string();
    let mut share = Share {
        team: word("team_id"),
        account: device.account.clone(),
        device: device.id.clone(),
        title: word("title"),
        app: word("app"),
        working: false,
        waiting: false,
        hands: serde_json::from_value(body["hands"].clone()).unwrap_or_default(),
    };
    let mut answer = json!({"id": id, "team_id": body["team_id"], "team_name": "Product"});
    {
        let mut inner = cloud.shares.inner();
        let member = inner
            .teams
            .get(&share.team)
            .is_some_and(|t| t.contains_key(&device.account));
        if !member {
            return error(StatusCode::NOT_FOUND, "team_not_found");
        }
        if inner.old {
            share.hands.clear();
        } else {
            let people = &inner.teams[&share.team];
            if !share.hands.iter().all(|hand| people.contains_key(hand)) {
                return error(StatusCode::CONFLICT, "hand_unavailable");
            }
            answer["hands"] = named(&inner, &share);
        }
        inner.shares.insert(id, share);
    }
    cloud.shares.tell(&device.id);
    Json(answer).into_response()
}

pub(crate) async fn end(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let device = match cloud.device_of(&headers) {
        Ok(device) => device,
        Err(status) => return error(status, "unauthorized"),
    };
    cloud
        .shares
        .inner()
        .shares
        .retain(|share, by| *share != id || by.device != device.id);
    cloud.shares.tell(&device.id);
    StatusCode::NO_CONTENT.into_response()
}

pub(crate) async fn read(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path((team, id)): Path<(String, Uuid)>,
    Json(body): Json<Value>,
) -> Response {
    pass_on(cloud, headers, team, id, body, false).await
}

pub(crate) async fn act(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    Path((team, id)): Path<(String, Uuid)>,
    Json(body): Json<Value>,
) -> Response {
    pass_on(cloud, headers, team, id, body, true).await
}

async fn pass_on(
    cloud: FakeCloud,
    headers: HeaderMap,
    team: String,
    id: Uuid,
    body: Value,
    acts: bool,
) -> Response {
    let Some(account) = cloud.account_of_token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    };
    let part = |name: &str| {
        URL_SAFE_NO_PAD
            .decode(body[name].as_str().unwrap_or_default())
            .unwrap_or_default()
    };
    let mut frame = Vec::new();
    if !cloud.shares.inner().old {
        frame.extend([u8::from(acts), account.len() as u8]);
        frame.extend(account.as_bytes());
    }
    frame.extend(id.as_bytes());
    frame.extend(part("key"));
    frame.extend(part("payload"));
    let (answer, answered) = oneshot::channel();
    {
        let mut inner = cloud.shares.inner();
        let member = inner
            .teams
            .get(&team)
            .is_some_and(|t| t.contains_key(&account));
        let Some(share) = inner.shares.get(&id).filter(|s| member && s.team == team) else {
            return refused();
        };
        if acts && !share.hands.contains(&account) {
            return error(StatusCode::FORBIDDEN, "cannot_reply");
        }
        let device = share.device.clone();
        if acts {
            inner.last_act = Some((device.clone(), frame.clone()));
        }
        let Some((_, host)) = inner.hosts.get(&device) else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "share_offline");
        };
        let _ = host.send(Out::Question(frame, answer));
    }
    match tokio::time::timeout(Duration::from_secs(30), answered).await {
        Ok(Ok(bytes)) if !bytes.is_empty() => bytes.into_response(),
        Ok(Ok(_)) => refused(),
        _ => error(StatusCode::SERVICE_UNAVAILABLE, "share_offline"),
    }
}

pub(crate) async fn host(
    State(cloud): State<FakeCloud>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    match cloud.device_of(&headers) {
        Ok(device) => ws.on_upgrade(move |socket| serve(cloud, device, socket)),
        Err(status) => error(status, "unauthorized"),
    }
}

async fn serve(cloud: FakeCloud, device: Device, mut socket: WebSocket) {
    let (tx, mut out) = mpsc::unbounded_channel();
    let conn = cloud.shares.next.fetch_add(1, Ordering::Relaxed);
    let _ = tx.send(Out::Shares);
    cloud
        .shares
        .inner()
        .hosts
        .insert(device.id.clone(), (conn, tx));
    let mut open: HashMap<[u8; 8], oneshot::Sender<Vec<u8>>> = HashMap::new();
    loop {
        tokio::select! {
            next = out.recv() => {
                let message = match next {
                    Some(Out::Question(asked, answer)) => {
                        let id = cloud.shares.next.fetch_add(1, Ordering::Relaxed).to_be_bytes();
                        open.insert(id, answer);
                        Message::Binary([id.as_slice(), &asked].concat().into())
                    }
                    Some(Out::Shares) => {
                        let inner = cloud.shares.inner();
                        let shares = inner
                            .shares
                            .iter()
                            .filter(|(_, share)| share.device == device.id);
                        let hands: HashMap<Uuid, Vec<String>> =
                            shares.map(|(id, share)| (*id, share.hands.clone())).collect();
                        let ids: Vec<&Uuid> = hands.keys().collect();
                        let mut said = json!({"type": "shares", "ids": ids});
                        if !inner.old {
                            said["hands"] = json!(hands);
                        }
                        Message::Text(said.to_string().into())
                    }
                    None => break,
                };
                if socket.send(message).await.is_err() { break }
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Binary(frame))) => {
                    if let Some((id, sealed)) = frame.split_first_chunk::<8>() {
                        if let Some(answer) = open.remove(id) {
                            let _ = answer.send(sealed.to_vec());
                        }
                    }
                }
                Some(Ok(Message::Text(text))) => {
                    let said: Value = serde_json::from_str(text.as_str()).unwrap_or_default();
                    let id = said["id"].as_str().and_then(|id| Uuid::parse_str(id).ok());
                    let mut inner = cloud.shares.inner();
                    if let Some(share) = id.and_then(|id| inner.shares.get_mut(&id)) {
                        share.title = said["title"].as_str().unwrap_or_default().to_string();
                        share.working = said["working"] == true;
                        share.waiting = said["waiting"] == true;
                    }
                }
                Some(Ok(_)) => {}
                _ => break,
            }
        }
    }
    let mut inner = cloud.shares.inner();
    if inner
        .hosts
        .get(&device.id)
        .is_some_and(|(id, _)| *id == conn)
    {
        inner.hosts.remove(&device.id);
    }
}
