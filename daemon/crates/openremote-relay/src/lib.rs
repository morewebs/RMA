//! Self-hostable zero-knowledge relay for OpenRemote.
//!
//! Preserves OpenRemote's exact wire contracts without ever storing or
//! decrypting payloads:
//! - **Cloud Noise Mesh (`/v1/openremote/relay`)**: forwards binary frames
//!   `[16-byte peer UUID][opaque Noise payload]` between authenticated devices
//!   in the same account room, swapping the destination UUID for the sender's.
//! - **Account-free Guest QR Pairing (`/v1/openremote/g/{room}/host` and
//!   `/v1/openremote/g/{room}`, plus `/g/...` aliases)**: verifies the host's
//!   32-byte secret against the 22-char `SHA-256(secret)[..16]` room id without
//!   persisting any secret, and bridges opaque AES-GCM request/reply packets
//!   while the invite secret stays strictly in the client's `#` URL fragment.
//! - **Hardening**: global and per-IP socket limits, room and per-room caps,
//!   strict binary/text frame ceilings (`1009`), bounded per-connection send
//!   queues, idle socket timeouts, constant-time token checks, and zero
//!   payload or credential logging.

pub mod config;
pub mod limits;

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, middleware};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

pub use config::{ConfigError, MAX_GUEST_PACKET_BYTES, RelayConfig, usage_text};
pub use limits::{
    ConnectionPermit, ConnectionTracker, LimitError, constant_time_eq, sha256_hex,
    validate_frame_size,
};

/// WebSocket close code when another socket replaces the same device id.
pub const CLOSE_REPLACED: u16 = 4001;
/// WebSocket close code when an administrator revokes the device.
pub const CLOSE_REVOKED: u16 = 4003;
/// WebSocket close code when a connection is idle past `idle_timeout_secs`.
pub const CLOSE_IDLE: u16 = 4008;
/// WebSocket close code when a peer's outbound queue overflows (slow reader).
pub const CLOSE_SLOW_CONSUMER: u16 = 4009;
/// WebSocket close code on graceful server shutdown / restart.
pub const CLOSE_RESTART: u16 = 1012;
/// RFC 6455 "message too big" close code when a frame exceeds `max_frame_bytes`.
pub const CLOSE_TOO_BIG: u16 = 1009;

const OUTBOUND_QUEUE_CAP: usize = 64;
const GUEST_REPLY_TIMEOUT: Duration = Duration::from_secs(20);
const ADMIN_BODY_CAP: usize = 16 * 1024;
const MESH_PING_INTERVAL_SECS: u64 = 25;

/// Errors returned by device registration helpers.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum RelayError {
    #[error("account_id cannot be empty")]
    EmptyAccountId,
    #[error("credential cannot be empty")]
    EmptyCredential,
}

/// Non-sensitive aggregate counters exposed via [`RelayState::stats`] and
/// `GET /admin/stats`. Contains zero account ids, device ids, IPs, or payloads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RelayStats {
    pub active_mesh_rooms: usize,
    pub active_guest_rooms: usize,
    pub active_clients: usize,
    pub registered_devices: usize,
    pub forwarded_frames: u64,
    pub rejected_frames: u64,
    pub guest_exchanges: u64,
}

#[derive(Clone)]
struct DeviceRecord {
    account_id: String,
    device_id: Uuid,
    revoked: bool,
}

#[derive(Default)]
struct DeviceRegistry {
    by_cred_hash: HashMap<String, DeviceRecord>,
    cred_hash_by_device: HashMap<Uuid, String>,
}

struct MeshConn {
    conn_id: u64,
    tx: mpsc::Sender<Message>,
    close_tx: mpsc::Sender<u16>,
}

struct GuestRequest {
    body: Vec<u8>,
    reply_tx: oneshot::Sender<Vec<u8>>,
}

struct GuestHostSlot {
    conn_id: u64,
    /// Single-slot lock ensuring at most one in-flight guest exchange per room.
    busy: Arc<tokio::sync::Mutex<()>>,
    req_tx: mpsc::Sender<GuestRequest>,
    close_tx: mpsc::Sender<u16>,
}

struct Inner {
    config: RelayConfig,
    tracker: Arc<ConnectionTracker>,
    devices: Mutex<DeviceRegistry>,
    mesh_rooms: Mutex<HashMap<String, HashMap<Uuid, MeshConn>>>,
    guest_rooms: Mutex<HashMap<String, GuestHostSlot>>,
    next_conn_id: AtomicU64,
    forwarded_frames: AtomicU64,
    rejected_frames: AtomicU64,
    guest_exchanges: AtomicU64,
}

/// Shared zero-knowledge relay state backing [`router`] and [`serve_with_listener`].
#[derive(Clone)]
pub struct RelayState {
    inner: Arc<Inner>,
}

impl RelayState {
    /// Creates a new in-memory zero-knowledge relay configured by `config`.
    pub fn new(config: RelayConfig) -> Self {
        let tracker = Arc::new(ConnectionTracker::new(
            config.max_clients,
            config.max_clients_per_ip,
        ));
        Self {
            inner: Arc::new(Inner {
                config,
                tracker,
                devices: Mutex::new(DeviceRegistry::default()),
                mesh_rooms: Mutex::new(HashMap::new()),
                guest_rooms: Mutex::new(HashMap::new()),
                next_conn_id: AtomicU64::new(1),
                forwarded_frames: AtomicU64::new(0),
                rejected_frames: AtomicU64::new(0),
                guest_exchanges: AtomicU64::new(0),
            }),
        }
    }

    /// Returns the immutable relay configuration.
    pub fn config(&self) -> &RelayConfig {
        &self.inner.config
    }

    /// Registers or replaces a device credential in memory (stored strictly as
    /// a SHA-256 hash; raw credentials are never retained).
    pub fn register_device(
        &self,
        account_id: &str,
        device_id: Uuid,
        credential: &str,
    ) -> Result<(), RelayError> {
        let account = account_id.trim();
        if account.is_empty() {
            return Err(RelayError::EmptyAccountId);
        }
        let cred = credential.trim();
        if cred.is_empty() {
            return Err(RelayError::EmptyCredential);
        }
        let hash = sha256_hex(cred.as_bytes());
        let mut reg = self.inner.devices.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old_hash) = reg.cred_hash_by_device.insert(device_id, hash.clone()) {
            reg.by_cred_hash.remove(&old_hash);
        }
        reg.by_cred_hash.insert(
            hash,
            DeviceRecord {
                account_id: account.to_string(),
                device_id,
                revoked: false,
            },
        );
        Ok(())
    }

    /// Marks `device_id` revoked and closes any active mesh socket with
    /// [`CLOSE_REVOKED`] (`4003`). Returns `true` when the device existed.
    pub fn revoke_device(&self, device_id: Uuid) -> bool {
        let account_opt = {
            let mut reg = self.inner.devices.lock().unwrap_or_else(|e| e.into_inner());
            let Some(hash) = reg.cred_hash_by_device.get(&device_id).cloned() else {
                return false;
            };
            let Some(rec) = reg.by_cred_hash.get_mut(&hash) else {
                return false;
            };
            rec.revoked = true;
            Some(rec.account_id.clone())
        };

        if let Some(account) = account_opt {
            let rooms = self
                .inner
                .mesh_rooms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(conn) = rooms.get(&account).and_then(|r| r.get(&device_id)) {
                let _ = conn.tx.try_send(text_msg(json!({ "type": "revoked" })));
                let _ = conn.close_tx.try_send(CLOSE_REVOKED);
            }
        }
        true
    }

    /// Returns aggregate non-sensitive counters.
    pub fn stats(&self) -> RelayStats {
        let active_mesh_rooms = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();
        let active_guest_rooms = self
            .inner
            .guest_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len();
        let registered_devices = self
            .inner
            .devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cred_hash_by_device
            .len();
        RelayStats {
            active_mesh_rooms,
            active_guest_rooms,
            active_clients: self.inner.tracker.active_clients(),
            registered_devices,
            forwarded_frames: self.inner.forwarded_frames.load(Ordering::Relaxed),
            rejected_frames: self.inner.rejected_frames.load(Ordering::Relaxed),
            guest_exchanges: self.inner.guest_exchanges.load(Ordering::Relaxed),
        }
    }

    /// Signals every active mesh and guest host WebSocket to close with
    /// [`CLOSE_RESTART`] (`1012`).
    pub fn shutdown_all(&self) {
        {
            let rooms = self
                .inner
                .mesh_rooms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for conn in rooms.values().flat_map(|r| r.values()) {
                let _ = conn.close_tx.try_send(CLOSE_RESTART);
            }
        }
        {
            let guests = self
                .inner
                .guest_rooms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for slot in guests.values() {
                let _ = slot.close_tx.try_send(CLOSE_RESTART);
            }
        }
    }

    fn authenticate_mesh_credential(&self, cred: &str) -> Result<DeviceRecord, StatusCode> {
        let hash = sha256_hex(cred.as_bytes());
        let reg = self.inner.devices.lock().unwrap_or_else(|e| e.into_inner());
        let Some(rec) = reg.by_cred_hash.get(&hash) else {
            return Err(StatusCode::UNAUTHORIZED);
        };
        if rec.revoked {
            return Err(StatusCode::GONE);
        }
        Ok(rec.clone())
    }

    fn total_active_rooms_locked(
        mesh_rooms: &HashMap<String, HashMap<Uuid, MeshConn>>,
        guest_rooms: &HashMap<String, GuestHostSlot>,
    ) -> usize {
        mesh_rooms.len() + guest_rooms.len()
    }

    fn check_mesh_room_capacity(
        &self,
        account_id: &str,
        device_id: Uuid,
    ) -> Result<(), LimitError> {
        let mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let guests = self
            .inner
            .guest_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(room) = mesh.get(account_id) {
            if !room.contains_key(&device_id)
                && room.len() >= self.inner.config.max_clients_per_room
            {
                return Err(LimitError::PerRoomLimitReached {
                    max: self.inner.config.max_clients_per_room,
                });
            }
            return Ok(());
        }
        if Self::total_active_rooms_locked(&mesh, &guests) >= self.inner.config.max_rooms {
            return Err(LimitError::MaxRoomsReached {
                max: self.inner.config.max_rooms,
            });
        }
        Ok(())
    }

    fn register_mesh_conn(
        &self,
        account_id: &str,
        device_id: Uuid,
        tx: mpsc::Sender<Message>,
        close_tx: mpsc::Sender<u16>,
    ) -> Result<u64, LimitError> {
        let conn_id = self.inner.next_conn_id.fetch_add(1, Ordering::Relaxed);
        let mut mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let guests = self
            .inner
            .guest_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let is_new_room = !mesh.contains_key(account_id);
        if is_new_room
            && Self::total_active_rooms_locked(&mesh, &guests) >= self.inner.config.max_rooms
        {
            return Err(LimitError::MaxRoomsReached {
                max: self.inner.config.max_rooms,
            });
        }
        if let Some(room) = mesh.get(account_id) {
            if !room.contains_key(&device_id)
                && room.len() >= self.inner.config.max_clients_per_room
            {
                return Err(LimitError::PerRoomLimitReached {
                    max: self.inner.config.max_clients_per_room,
                });
            }
        }
        drop(guests);

        let room = mesh.entry(account_id.to_string()).or_default();
        let online: Vec<String> = room
            .keys()
            .filter(|peer| **peer != device_id)
            .map(Uuid::to_string)
            .collect();
        let _ = tx.try_send(text_msg(json!({
            "type": "hello",
            "protocol": 1,
            "device_id": device_id.to_string(),
            "account_id": account_id,
            "online": online,
            "ping_interval_s": MESH_PING_INTERVAL_SECS,
            "max_frame": self.inner.config.max_frame_bytes,
        })));

        match room.insert(
            device_id,
            MeshConn {
                conn_id,
                tx,
                close_tx,
            },
        ) {
            Some(old) => {
                let _ = old.close_tx.try_send(CLOSE_REPLACED);
            }
            None => {
                for (peer_id, peer_conn) in room.iter() {
                    if *peer_id != device_id {
                        let _ = peer_conn.tx.try_send(text_msg(json!({
                            "type": "presence",
                            "device_id": device_id.to_string(),
                            "online": true,
                        })));
                    }
                }
            }
        }
        Ok(conn_id)
    }

    fn unregister_mesh_conn(&self, account_id: &str, device_id: Uuid, conn_id: u64) {
        let mut mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(room) = mesh.get_mut(account_id) else {
            return;
        };
        if room.get(&device_id).is_some_and(|c| c.conn_id == conn_id) {
            room.remove(&device_id);
            for peer_conn in room.values() {
                let _ = peer_conn.tx.try_send(text_msg(json!({
                    "type": "presence",
                    "device_id": device_id.to_string(),
                    "online": false,
                })));
            }
            if room.is_empty() {
                mesh.remove(account_id);
            }
        }
    }

    fn forward_mesh_frame(&self, account_id: &str, dst: Uuid, frame: Vec<u8>) -> bool {
        let mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(conn) = mesh.get(account_id).and_then(|r| r.get(&dst)) else {
            return false;
        };
        match conn.tx.try_send(Message::Binary(frame.into())) {
            Ok(()) => {
                self.inner.forwarded_frames.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                let _ = conn.close_tx.try_send(CLOSE_SLOW_CONSUMER);
                self.inner.rejected_frames.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }

    fn reply_mesh(&self, account_id: &str, device_id: Uuid, conn_id: u64, msg: Message) {
        let mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(conn) = mesh
            .get(account_id)
            .and_then(|r| r.get(&device_id))
            .filter(|c| c.conn_id == conn_id)
        {
            let _ = conn.tx.try_send(msg);
        }
    }

    fn check_guest_room_capacity(&self, room: &str) -> Result<(), LimitError> {
        let mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let guests = self
            .inner
            .guest_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guests.contains_key(room) {
            return Ok(());
        }
        if Self::total_active_rooms_locked(&mesh, &guests) >= self.inner.config.max_rooms {
            return Err(LimitError::MaxRoomsReached {
                max: self.inner.config.max_rooms,
            });
        }
        Ok(())
    }

    fn register_guest_host(
        &self,
        room: &str,
        req_tx: mpsc::Sender<GuestRequest>,
        close_tx: mpsc::Sender<u16>,
    ) -> Result<u64, LimitError> {
        let conn_id = self.inner.next_conn_id.fetch_add(1, Ordering::Relaxed);
        let mesh = self
            .inner
            .mesh_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut guests = self
            .inner
            .guest_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !guests.contains_key(room)
            && Self::total_active_rooms_locked(&mesh, &guests) >= self.inner.config.max_rooms
        {
            return Err(LimitError::MaxRoomsReached {
                max: self.inner.config.max_rooms,
            });
        }
        drop(mesh);

        if let Some(old) = guests.insert(
            room.to_string(),
            GuestHostSlot {
                conn_id,
                busy: Arc::new(tokio::sync::Mutex::new(())),
                req_tx,
                close_tx,
            },
        ) {
            let _ = old.close_tx.try_send(CLOSE_REPLACED);
        }
        Ok(conn_id)
    }

    fn unregister_guest_host(&self, room: &str, conn_id: u64) {
        let mut guests = self
            .inner
            .guest_rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guests.get(room).is_some_and(|slot| slot.conn_id == conn_id) {
            guests.remove(room);
        }
    }
}

/// Computes the exact 22-character base64url guest room id from a 32-byte host
/// secret (`URL_SAFE_NO_PAD.encode(&sha256(secret)[..16])`).
pub fn guest_room_id(host_secret: &[u8; 32]) -> String {
    let digest = Sha256::digest(host_secret);
    URL_SAFE_NO_PAD.encode(&digest[..16])
}

/// Validates that `room` is a well-formed 22-char base64url guest room id.
pub fn is_valid_guest_room(room: &str) -> bool {
    room.len() == 22
        && room
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Builds the full Axum [`Router`] for `openremote-relay`.
pub fn router(state: RelayState) -> Router {
    let guest_post = Router::new()
        .route("/v1/openremote/g/{room}", post(guest_exchange))
        .route("/g/{room}", post(guest_exchange))
        .layer(DefaultBodyLimit::max(MAX_GUEST_PACKET_BYTES));

    let admin_routes = Router::new()
        .route("/admin/devices", post(admin_register_device))
        .route("/admin/devices/{id}", delete(admin_revoke_device))
        .route("/admin/stats", get(admin_stats))
        .layer(DefaultBodyLimit::max(ADMIN_BODY_CAP));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/openremote/relay", get(mesh_relay_ws))
        .route("/v1/openremote/g/{room}/host", get(guest_host_ws))
        .route("/g/{room}/host", get(guest_host_ws))
        .merge(guest_post)
        .merge(admin_routes)
        .layer(middleware::from_fn(cors_layer))
        .with_state(state)
}

/// Serves `state` on `listener` with per-peer `SocketAddr` extraction and
/// graceful shutdown closing all active WebSockets cleanly.
pub async fn serve_with_listener<F>(
    listener: TcpListener,
    state: RelayState,
    shutdown: F,
) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let app = router(state.clone());
    let shutdown_state = state.clone();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown.await;
        shutdown_state.shutdown_all();
    })
    .await
}

async fn cors_layer(request: axum::extract::Request, next: middleware::Next) -> Response {
    let preflight = request.method() == Method::OPTIONS;
    let mut response = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        header::HeaderValue::from_static("*"),
    );
    if preflight {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            header::HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            header::HeaderValue::from_static("authorization, content-type"),
        );
        headers.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            header::HeaderValue::from_static("600"),
        );
    }
    response
}

async fn healthz() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "status": "ok",
            "service": "openremote-relay",
            "protocol": 1,
        })),
    )
}

async fn mesh_relay_ws(
    State(state): State<RelayState>,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    ws: WebSocketUpgrade,
) -> Response {
    let subprotocol = subprotocol_credential(&headers).map(str::to_string);
    let cred = match bearer(&headers) {
        Some(token) => token.to_string(),
        None => match subprotocol.clone() {
            Some(token) => token,
            None => return StatusCode::UNAUTHORIZED.into_response(),
        },
    };
    let device = match state.authenticate_mesh_credential(&cred) {
        Ok(rec) => rec,
        Err(status) => return status.into_response(),
    };

    let ip = peer_ip(&extensions);
    let permit = match state.inner.tracker.try_acquire(ip) {
        Ok(permit) => permit,
        Err(LimitError::PerIpLimitReached { .. }) => {
            return StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };

    if let Err(err) = state.check_mesh_room_capacity(&device.account_id, device.device_id) {
        drop(permit);
        return match err {
            LimitError::PerRoomLimitReached { .. } => StatusCode::TOO_MANY_REQUESTS.into_response(),
            _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    }

    // Configure WebSocket frame ceiling slightly above `max_frame_bytes` so
    // oversized frames reach the handler and produce RFC 6455 close code 1009.
    let ws_cap = state.inner.config.max_frame_bytes.saturating_add(1024);
    let ws = ws.max_message_size(ws_cap).max_frame_size(ws_cap);
    let ws = match subprotocol {
        Some(token) => ws.protocols([format!("cred.{token}")]),
        None => ws,
    };

    ws.on_upgrade(move |socket| {
        run_mesh_socket(state, device.account_id, device.device_id, permit, socket)
    })
}

async fn run_mesh_socket(
    state: RelayState,
    account_id: String,
    device_id: Uuid,
    _permit: ConnectionPermit,
    socket: WebSocket,
) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Message>(OUTBOUND_QUEUE_CAP);
    let (close_tx, mut close_rx) = mpsc::channel::<u16>(1);

    let conn_id =
        match state.register_mesh_conn(&account_id, device_id, tx.clone(), close_tx.clone()) {
            Ok(id) => id,
            Err(_) => {
                let _ = sink
                    .send(Message::Close(Some(CloseFrame {
                        code: CLOSE_RESTART,
                        reason: "".into(),
                    })))
                    .await;
                return;
            }
        };

    let writer = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                Some(code) = close_rx.recv() => {
                    if code == CLOSE_REVOKED {
                        if let Ok(msg) = rx.try_recv() {
                            let _ = sink.send(msg).await;
                        }
                    }
                    let _ = sink
                        .send(Message::Close(Some(CloseFrame {
                            code,
                            reason: "".into(),
                        })))
                        .await;
                    break;
                }
                maybe_msg = rx.recv() => {
                    let Some(msg) = maybe_msg else {
                        break;
                    };
                    if sink.send(msg).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    let max_frame = state.inner.config.max_frame_bytes;
    let idle_timeout = state.inner.config.idle_timeout();

    loop {
        match tokio::time::timeout(idle_timeout, stream.next()).await {
            Err(_) => {
                let _ = close_tx.try_send(CLOSE_IDLE);
                break;
            }
            Ok(None) | Ok(Some(Err(_))) => break,
            Ok(Some(Ok(msg))) => match msg {
                Message::Binary(data) => {
                    if validate_frame_size(data.len(), max_frame).is_err() {
                        state.inner.rejected_frames.fetch_add(1, Ordering::Relaxed);
                        let _ = close_tx.try_send(CLOSE_TOO_BIG);
                        break;
                    }
                    if data.len() <= 16 {
                        continue;
                    }
                    let Ok(dst) = Uuid::from_slice(&data[..16]) else {
                        continue;
                    };
                    let mut frame = Vec::with_capacity(data.len());
                    frame.extend_from_slice(device_id.as_bytes());
                    frame.extend_from_slice(&data[16..]);
                    if !state.forward_mesh_frame(&account_id, dst, frame) {
                        state.reply_mesh(
                            &account_id,
                            device_id,
                            conn_id,
                            text_msg(json!({
                                "type": "undeliverable",
                                "peer": dst.to_string(),
                            })),
                        );
                    }
                }
                Message::Text(text) => {
                    if validate_frame_size(text.len(), max_frame).is_err() {
                        state.inner.rejected_frames.fetch_add(1, Ordering::Relaxed);
                        let _ = close_tx.try_send(CLOSE_TOO_BIG);
                        break;
                    }
                    if is_ping_json(text.as_str()) {
                        state.reply_mesh(
                            &account_id,
                            device_id,
                            conn_id,
                            text_msg(json!({ "type": "pong" })),
                        );
                    }
                }
                Message::Ping(_) | Message::Pong(_) => {}
                Message::Close(_) => break,
            },
        }
    }

    state.unregister_mesh_conn(&account_id, device_id, conn_id);
    drop(tx);
    drop(close_tx);
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
}

async fn guest_host_ws(
    State(state): State<RelayState>,
    Path(room): Path<String>,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    ws: WebSocketUpgrade,
) -> Response {
    if !is_valid_guest_room(&room) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(token) = bearer(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(decoded) = URL_SAFE_NO_PAD.decode(token.as_bytes()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(secret) = <[u8; 32]>::try_from(decoded.as_slice()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let expected_room = guest_room_id(&secret);
    if !constant_time_eq(expected_room.as_bytes(), room.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let ip = peer_ip(&extensions);
    let permit = match state.inner.tracker.try_acquire(ip) {
        Ok(permit) => permit,
        Err(LimitError::PerIpLimitReached { .. }) => {
            return StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };

    if state.check_guest_room_capacity(&room).is_err() {
        drop(permit);
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }

    let ws_cap = state.inner.config.max_frame_bytes.max(32 * 1024);
    ws.max_message_size(ws_cap)
        .max_frame_size(ws_cap)
        .on_upgrade(move |socket| run_guest_host_socket(state, room, permit, socket))
}

async fn run_guest_host_socket(
    state: RelayState,
    room: String,
    _permit: ConnectionPermit,
    mut socket: WebSocket,
) {
    if socket.send(Message::Text("guest-v1".into())).await.is_err() {
        return;
    }

    let (req_tx, mut req_rx) = mpsc::channel::<GuestRequest>(1);
    let (close_tx, mut close_rx) = mpsc::channel::<u16>(1);
    let conn_id = match state.register_guest_host(&room, req_tx, close_tx) {
        Ok(id) => id,
        Err(_) => {
            let _ = socket
                .send(Message::Close(Some(CloseFrame {
                    code: CLOSE_RESTART,
                    reason: "".into(),
                })))
                .await;
            return;
        }
    };

    let idle_timeout = state.inner.config.idle_timeout();
    let ping_every = Duration::from_secs((state.inner.config.idle_timeout_secs / 2).clamp(2, 25));
    let mut ping_tick = tokio::time::interval(ping_every);
    ping_tick.tick().await;
    let mut last_seen = tokio::time::Instant::now();

    loop {
        tokio::select! {
            Some(code) = close_rx.recv() => {
                let _ = socket
                    .send(Message::Close(Some(CloseFrame {
                        code,
                        reason: "".into(),
                    })))
                    .await;
                break;
            }
            _ = ping_tick.tick() => {
                if last_seen.elapsed() >= idle_timeout {
                    let _ = socket
                        .send(Message::Close(Some(CloseFrame {
                            code: CLOSE_IDLE,
                            reason: "".into(),
                        })))
                        .await;
                    break;
                }
                if socket.send(Message::Ping(Bytes::new())).await.is_err() {
                    break;
                }
            }
            Some(req) = req_rx.recv() => {
                if socket.send(Message::Binary(req.body.into())).await.is_err() {
                    break;
                }
                let mut host_broken = false;
                let deadline = tokio::time::Instant::now() + GUEST_REPLY_TIMEOUT;
                loop {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match tokio::time::timeout(remaining, socket.next()).await {
                        Ok(Some(Ok(Message::Binary(reply)))) => {
                            last_seen = tokio::time::Instant::now();
                            let _ = req.reply_tx.send(reply.to_vec());
                            break;
                        }
                        Ok(Some(Ok(Message::Pong(_)))) | Ok(Some(Ok(Message::Ping(_)))) => {
                            last_seen = tokio::time::Instant::now();
                        }
                        Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => {
                            host_broken = true;
                            break;
                        }
                        Ok(Some(Ok(Message::Text(_)))) => {
                            last_seen = tokio::time::Instant::now();
                        }
                        Err(_) => break,
                    }
                }
                if host_broken {
                    break;
                }
            }
            incoming = socket.next() => {
                match incoming {
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Ping(_))) => {
                        last_seen = tokio::time::Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {
                        last_seen = tokio::time::Instant::now();
                    }
                }
            }
        }
    }

    state.unregister_guest_host(&room, conn_id);
}

async fn guest_exchange(
    State(state): State<RelayState>,
    Path(room): Path<String>,
    body: Bytes,
) -> Response {
    if !is_valid_guest_room(&room) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if body.is_empty() || body.len() > MAX_GUEST_PACKET_BYTES {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }

    let slot = {
        let guests = self_guest_rooms(&state);
        guests
            .get(&room)
            .map(|s| (Arc::clone(&s.busy), s.req_tx.clone()))
    };
    let Some((busy, req_tx)) = slot else {
        return (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response();
    };

    let Ok(_guard) = busy.try_lock() else {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    };

    let (reply_tx, reply_rx) = oneshot::channel();
    if req_tx
        .try_send(GuestRequest {
            body: body.to_vec(),
            reply_tx,
        })
        .is_err()
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    }

    match tokio::time::timeout(GUEST_REPLY_TIMEOUT, reply_rx).await {
        Ok(Ok(reply)) if !reply.is_empty() => {
            state.inner.guest_exchanges.fetch_add(1, Ordering::Relaxed);
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "application/octet-stream"),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                reply,
            )
                .into_response()
        }
        Ok(Ok(_)) => (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response(),
        Ok(Err(_)) => (
            StatusCode::BAD_GATEWAY,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response(),
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response(),
    }
}

fn self_guest_rooms(
    state: &RelayState,
) -> std::sync::MutexGuard<'_, HashMap<String, GuestHostSlot>> {
    state
        .inner
        .guest_rooms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn require_admin(state: &RelayState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let Some(expected) = state.inner.config.admin_token.as_deref() else {
        return Err(StatusCode::NOT_FOUND);
    };
    let Some(presented) = bearer(headers) else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    if !constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

#[derive(Deserialize)]
struct RegisterDeviceBody {
    account_id: String,
    device_id: Uuid,
    credential: String,
}

async fn admin_register_device(
    State(state): State<RelayState>,
    headers: HeaderMap,
    Json(body): Json<RegisterDeviceBody>,
) -> Response {
    if let Err(status) = require_admin(&state, &headers) {
        return status.into_response();
    }
    match state.register_device(&body.account_id, body.device_id, &body.credential) {
        Ok(()) => (
            StatusCode::CREATED,
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "registered": true, "device_id": body.device_id })),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn admin_revoke_device(
    State(state): State<RelayState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    if let Err(status) = require_admin(&state, &headers) {
        return status.into_response();
    }
    if state.revoke_device(id) {
        (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "revoked": true, "device_id": id })),
        )
            .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn admin_stats(State(state): State<RelayState>, headers: HeaderMap) -> Response {
    if let Err(status) = require_admin(&state, &headers) {
        return status.into_response();
    }
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Json(state.stats()),
    )
        .into_response()
}

fn text_msg(value: serde_json::Value) -> Message {
    Message::Text(value.to_string().into())
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

fn subprotocol_credential(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .and_then(|offered| {
            offered
                .split(',')
                .map(str::trim)
                .find_map(|one| one.strip_prefix("cred."))
        })
        .filter(|cred| !cred.trim().is_empty())
}

fn peer_ip(extensions: &axum::http::Extensions) -> IpAddr {
    extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

fn is_ping_json(raw: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_string))
        .as_deref()
        == Some("ping")
}
