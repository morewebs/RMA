//! Chats shared with a team, as the gateway carries them: the sharing
//! computer's socket (`GET /shares/host`), the share it makes and ends, and a
//! teammate's sealed question handed to it. Who is in a team is what the test
//! says with [`FakeCloud::set_team`].

use std::collections::{HashMap, HashSet};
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
}

#[derive(Default)]
struct Inner {
    /// Team id to the accounts in it.
    teams: HashMap<String, HashSet<String>>,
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
        let people: HashSet<String> = emails.iter().map(|email| self.account_id(email)).collect();
        let hosts: Vec<String> = {
            let mut inner = self.shares.inner();
            inner
                .shares
                .retain(|_, share| share.team != team || people.contains(&share.account));
            inner.teams.insert(team.to_string(), people);
            inner.hosts.keys().cloned().collect()
        };
        for host in hosts {
            self.shares.tell(&host);
        }
    }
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
    if !inner.teams.get(&team).is_some_and(|t| t.contains(&account)) {
        return error(StatusCode::NOT_FOUND, "team_not_found");
    }
    let shares: Vec<Value> = inner
        .shares
        .iter()
        .filter(|(_, share)| share.team == team)
        .map(|(id, share)| {
            json!({
                "id": id, "title": share.title, "app": share.app, "account_id": share.account,
                "device_id": share.device, "key": keys.get(&share.device),
                "mine": share.account == account, "working": share.working,
                "online": inner.hosts.contains_key(&share.device),
            })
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
    let share = Share {
        team: word("team_id"),
        account: device.account.clone(),
        device: device.id.clone(),
        title: word("title"),
        app: word("app"),
        working: false,
    };
    {
        let mut inner = cloud.shares.inner();
        let member = inner
            .teams
            .get(&share.team)
            .is_some_and(|t| t.contains(&device.account));
        if !member {
            return error(StatusCode::NOT_FOUND, "team_not_found");
        }
        inner.shares.insert(id, share);
    }
    cloud.shares.tell(&device.id);
    Json(json!({"id": id, "team_id": body["team_id"], "team_name": "Product"})).into_response()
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
    let Some(account) = cloud.account_of_token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    };
    let part = |name: &str| {
        URL_SAFE_NO_PAD
            .decode(body[name].as_str().unwrap_or_default())
            .unwrap_or_default()
    };
    let mut frame = id.as_bytes().to_vec();
    frame.extend(part("key"));
    frame.extend(part("payload"));
    let (answer, answered) = oneshot::channel();
    {
        let inner = cloud.shares.inner();
        let member = inner.teams.get(&team).is_some_and(|t| t.contains(&account));
        let Some(share) = inner.shares.get(&id).filter(|s| member && s.team == team) else {
            return refused();
        };
        let Some((_, host)) = inner.hosts.get(&share.device) else {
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
                        let ids: Vec<Uuid> = cloud
                            .shares
                            .inner()
                            .shares
                            .iter()
                            .filter(|(_, share)| share.device == device.id)
                            .map(|(id, _)| *id)
                            .collect();
                        Message::Text(json!({"type": "shares", "ids": ids}).to_string().into())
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
