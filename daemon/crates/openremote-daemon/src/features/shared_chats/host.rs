//! This computer's side of a shared chat: the socket to the gateway, kept
//! open while anything is shared, and the answers to what teammates ask.
//!
//! The gateway says who asks and has checked that they may read. This side
//! checks its own record of the share again, and answers only from the
//! chat's [`Transcript`]. Nothing here can reach another chat, another route
//! or anything that changes the chat.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use std::time::Duration;

use axum::http::{Uri, header};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use openremote_cloud::{Cloud, link};
use openremote_core::{Session, SessionId, SessionStatus};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Mutex, OwnedMutexGuard, broadcast, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{
    Message, client::IntoClientRequest, protocol::WebSocketConfig,
};
use tokio_tungstenite::{WebSocketStream, client_async_with_config};
use uuid::Uuid;

use super::transcript::{Head, Log, Page, Transcript};
use super::{MAX_SHARES, Share, SharedChats};
use crate::supervisor::Supervisor;

type Socket = WebSocketStream<Box<dyn openremote_cloud::https::Io>>;

const CONNECT_WITHIN: Duration = Duration::from_secs(12);
const SEND_WITHIN: Duration = Duration::from_secs(20);
/// The gateway pings every 20 seconds.
const SILENCE: Duration = Duration::from_secs(55);
const TICK: Duration = Duration::from_secs(5);
/// How long a question waits for something new. The gateway gives up on an
/// answer after 30 seconds.
const WAIT: Duration = Duration::from_secs(20);
/// What arrives together is told together.
const GATHER: Duration = Duration::from_millis(300);
const MAX_FRAME: usize = 256 * 1024;
const MAX_OPEN: usize = 256;
/// A picture's part, which base64 makes a third longer.
const PICTURE_BYTES: u64 = 150 * 1024;

/// What a teammate can ask. All of it reads.
#[derive(Deserialize)]
#[serde(tag = "q", rename_all = "snake_case")]
enum Question {
    /// The chat's newest part; what is older than `before`; or what came
    /// `from` some place on, waiting for it when `wait` says so.
    Read {
        #[serde(default)]
        from: Option<u64>,
        #[serde(default)]
        before: Option<u64>,
        /// The transcript those places are in. In another one they mean
        /// nothing, and the answer is the newest part.
        #[serde(default)]
        part: Option<String>,
        #[serde(default)]
        wait: bool,
        /// Whether the chat was working when the reader last heard, so that
        /// a change of it ends the wait.
        #[serde(default)]
        working: Option<bool>,
    },
    /// A part of a picture that is in one of the messages.
    Picture {
        blob: String,
        #[serde(default)]
        offset: u64,
    },
}

/// Where in a transcript a teammate reads.
struct Place {
    from: Option<u64>,
    before: Option<u64>,
    part: Option<String>,
}

/// One shared chat.
struct Live {
    session: SessionId,
    /// Empty until somebody reads it.
    transcript: Arc<Mutex<Transcript>>,
    changed: watch::Sender<u64>,
}

impl Live {
    fn new(session: SessionId) -> Arc<Self> {
        Arc::new(Self {
            session,
            transcript: Arc::default(),
            changed: watch::channel(0).0,
        })
    }

    fn poke(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// The transcript as far as the chat is now. The file is read off the
    /// async threads and without holding up the chats; readers who ask at the
    /// same time wait for one of them to read it.
    async fn read(&self, supervisor: Arc<Supervisor>) -> Option<OwnedMutexGuard<Transcript>> {
        let mut transcript = Arc::clone(&self.transcript).lock_owned().await;
        let session = self.session;
        let read = tokio::task::spawn_blocking(move || {
            let log = || {
                supervisor.with_store(|store| Log {
                    file: store.event_log(&session),
                    head: store.head(&session),
                    rewinds: store.rewinds(&session),
                })
            };
            transcript.follow(log).map(|()| transcript)
        });
        read.await.ok()?.ok()
    }
}

fn working(session: &Session) -> bool {
    matches!(
        session.status,
        SessionStatus::Working | SessionStatus::Starting
    )
}

fn title(session: &Session) -> &str {
    session
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("New chat")
}

pub(super) struct Host {
    pub(super) shared: Arc<SharedChats>,
    pub(super) cloud: Arc<Cloud>,
    /// Weak, so the daemon's state can go while this waits.
    pub(super) supervisor: Weak<Supervisor>,
}

impl Host {
    pub(super) async fn run(self: Arc<Self>) {
        let mut delay = Duration::from_secs(1);
        // Kept when the socket is lost, so readers go on where they were.
        let mut chats = HashMap::new();
        loop {
            if self.supervisor.strong_count() == 0 {
                return;
            }
            let me = self.cloud.device_id();
            if me.is_none() || self.shared.open(me).is_empty() {
                // Nothing is shared: no socket.
                chats.clear();
                let rest = Duration::from_secs(60);
                let _ = tokio::time::timeout(rest, self.shared.wake.notified()).await;
                delay = Duration::from_secs(1);
                continue;
            }
            if let Ok(Some(socket)) = tokio::time::timeout(CONNECT_WITHIN, self.connect()).await {
                delay = Duration::from_secs(1);
                self.serve(socket, &mut chats).await;
            }
            let _ = tokio::time::timeout(delay, self.shared.wake.notified()).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
    }

    /// Tells the gateway what ended here. On its own, so that a gateway that
    /// is slow to hear it holds up no reader.
    pub(super) async fn finish(self: Arc<Self>) {
        while self.supervisor.strong_count() > 0 {
            self.shared.finish_ended(&self.cloud).await;
            // What could not be ended yet is tried again.
            let rest = Duration::from_secs(60);
            let _ = tokio::time::timeout(rest, self.shared.ended.notified()).await;
        }
    }

    async fn connect(&self) -> Option<Socket> {
        let base = &self.cloud.config().api_base;
        let (scheme, rest) = base.split_once("://")?;
        let scheme = if scheme == "https" { "wss" } else { "ws" };
        let uri: Uri = format!("{scheme}://{rest}/shares/host").parse().ok()?;
        let mut request = uri.to_string().into_client_request().ok()?;
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {}", self.cloud.device_credential()?)
                .parse()
                .ok()?,
        );
        let stream = self.cloud.http().connect(&uri).await.ok()?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME))
            .max_frame_size(Some(MAX_FRAME));
        let (socket, _) = client_async_with_config(request, stream, Some(config))
            .await
            .ok()?;
        Some(socket)
    }

    async fn serve(self: &Arc<Self>, mut socket: Socket, chats: &mut HashMap<Uuid, Arc<Live>>) {
        let Some(mut events) = self.supervisor.upgrade().map(|s| s.subscribe()) else {
            return;
        };
        let me = self.cloud.device_id();
        let mut told: HashMap<Uuid, (String, String, bool)> = HashMap::new();
        // The shares the gateway last named, once it has.
        let mut listed: Option<HashSet<Uuid>> = None;
        let mut answers: JoinSet<Vec<u8>> = JoinSet::new();
        let mut tick = tokio::time::interval(TICK);
        let mut heard = Instant::now();
        // Something may have changed in what is shared or in what is said of it.
        let mut look = true;
        loop {
            let open = self.shared.open(me);
            if open.is_empty() || self.cloud.device_id() != me {
                let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
                return;
            }
            chats.retain(|id, _| open.iter().any(|share| share.id == *id));
            told.retain(|id, _| chats.contains_key(id));
            for share in &open {
                chats
                    .entry(share.id)
                    .or_insert_with(|| Live::new(share.session));
            }
            let news = if std::mem::take(&mut look) {
                self.news(&open, &mut told)
            } else {
                Vec::new()
            };
            for said in news {
                if !send(&mut socket, Message::Text(said.into())).await {
                    return;
                }
            }
            tokio::select! {
                message = socket.next() => {
                    heard = Instant::now();
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            if let Some(ids) = share_list(text.as_str()) {
                                self.shared.reconcile(me, &ids);
                                listed = Some(ids);
                            }
                        }
                        Some(Ok(Message::Binary(frame))) => {
                            let Some((exchange, asked)) = frame.split_first_chunk::<8>() else {
                                continue;
                            };
                            let mut reply = exchange.to_vec();
                            if answers.len() >= MAX_OPEN {
                                if !send(&mut socket, Message::Binary(reply.into())).await { return }
                                continue;
                            }
                            let asked = asked.to_vec();
                            let host = Arc::clone(self);
                            let chat = asked
                                .first_chunk::<16>()
                                .and_then(|id| chats.get(&Uuid::from_bytes(*id)))
                                .cloned();
                            answers.spawn(async move {
                                // An empty answer is a refusal.
                                if let Some(chat) = chat {
                                    reply.extend(host.answer(&chat, &asked).await.unwrap_or_default());
                                }
                                reply
                            });
                        }
                        // Reading the ping queued its pong.
                        Some(Ok(Message::Ping(_))) => {
                            if !matches!(tokio::time::timeout(SEND_WITHIN, socket.flush()).await, Ok(Ok(()))) { return }
                        }
                        Some(Ok(Message::Pong(_))) => {}
                        _ => return,
                    }
                }
                Some(answer) = answers.join_next(), if !answers.is_empty() => {
                    if let Ok(answer) = answer {
                        if !send(&mut socket, Message::Binary(answer.into())).await { return }
                    }
                }
                event = events.recv() => match event {
                    Ok(raw) => {
                        if let Ok(Head { session_id, .. }) = serde_json::from_str(&raw) {
                            for chat in chats.values().filter(|chat| chat.session == session_id) {
                                chat.poke();
                                look = true;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        chats.values().for_each(|chat| chat.poke());
                        look = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                () = self.shared.wake.notified() => look = true,
                _ = tick.tick() => {
                    if heard.elapsed() > SILENCE { return }
                    if let Some(ids) = &listed {
                        self.shared.reconcile(me, ids);
                    }
                    look = true;
                }
            }
        }
    }

    /// What the list of shared chats does not know yet. A chat that was
    /// deleted here is shared no longer.
    fn news(
        &self,
        open: &[Share],
        told: &mut HashMap<Uuid, (String, String, bool)>,
    ) -> Vec<String> {
        let Some(supervisor) = self.supervisor.upgrade() else {
            return Vec::new();
        };
        let mut news = Vec::new();
        for share in open {
            let Ok(session) = supervisor.session(&share.session) else {
                self.shared.end(share.session);
                continue;
            };
            let now = (
                title(&session).to_string(),
                session.harness.clone(),
                working(&session),
            );
            if told.get(&share.id) == Some(&now) {
                continue;
            }
            news.push(
                json!({
                    "type": "state", "id": share.id, "title": now.0, "app": now.1, "working": now.2,
                    "active_at": session.updated_at / 1000,
                })
                .to_string(),
            );
            told.insert(share.id, now);
        }
        news
    }

    /// The sealed answer to `[16 share][32 reader's key][sealed question]`, or
    /// None: it is refused.
    async fn answer(&self, chat: &Arc<Live>, asked: &[u8]) -> Option<Vec<u8>> {
        let (share, rest) = asked.split_first_chunk::<16>()?;
        let (reader, sealed) = rest.split_first_chunk::<32>()?;
        let private = self.cloud.identity()?.private_key()?;
        let (question, reply) = link::hear_share(&private, reader, share, sealed).ok()?;
        let answer = match serde_json::from_slice(&question).ok()? {
            Question::Read {
                from,
                before,
                part,
                wait,
                working,
            } => {
                let place = Place { from, before, part };
                self.read(chat, place, wait.then_some(working)).await?
            }
            Question::Picture { blob, offset } => self.picture(chat, blob, offset).await?,
        };
        // Sharing may have stopped while this waited.
        let id = Uuid::from_bytes(*share);
        let open = self.shared.open(self.cloud.device_id());
        if !open.iter().any(|share| share.id == id) {
            return None;
        }
        reply.seal(answer.to_string().as_bytes()).ok()
    }

    async fn read(&self, chat: &Live, place: Place, wait: Option<Option<bool>>) -> Option<Value> {
        let Place { from, before, part } = place;
        let mut changed = chat.changed.subscribe();
        let until = Instant::now() + WAIT;
        loop {
            changed.borrow_and_update();
            let supervisor = self.supervisor.upgrade()?;
            let session = supervisor.session(&chat.session).ok()?;
            let working = working(&session);
            let transcript = chat.read(supervisor).await?;
            let same = part.as_deref() == Some(transcript.id());
            let settled = same
                && from.is_some_and(|from| !transcript.has_after(from))
                && wait.is_some_and(|was| was.is_none_or(|was| was == working));
            if !settled || Instant::now() >= until {
                let Page {
                    events,
                    before,
                    next,
                    more,
                } = match from.filter(|_| same) {
                    Some(from) => transcript.forward(from),
                    None => transcript.backward(before.filter(|_| same)),
                };
                return Some(json!({
                    "title": title(&session), "app": session.harness, "working": working,
                    "part": transcript.id(), "events": events, "before": before, "next": next, "more": more,
                }));
            }
            drop(transcript);
            if tokio::time::timeout_at(until, changed.changed())
                .await
                .is_ok()
            {
                tokio::time::sleep(GATHER).await;
            }
        }
    }

    async fn picture(&self, chat: &Live, blob: String, offset: u64) -> Option<Value> {
        if !chat.read(self.supervisor.upgrade()?).await?.shows(&blob) {
            return None;
        }
        let blobs = self.supervisor.upgrade()?.blobs();
        let part =
            tokio::task::spawn_blocking(move || blobs.get_part(&blob, offset, PICTURE_BYTES));
        let (mime, bytes, size) = part.await.ok()?.ok()??;
        Some(json!({"mime": mime, "size": size, "data": STANDARD.encode(bytes)}))
    }
}

fn share_list(text: &str) -> Option<HashSet<Uuid>> {
    #[derive(Deserialize)]
    struct Shares {
        r#type: String,
        ids: Vec<Uuid>,
    }
    let said: Shares = serde_json::from_str(text).ok()?;
    let whole = said.r#type == "shares" && said.ids.len() <= MAX_SHARES;
    whole.then(|| said.ids.into_iter().collect())
}

async fn send(socket: &mut Socket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_WITHIN, socket.send(message)).await,
        Ok(Ok(()))
    )
}
