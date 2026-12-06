use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures_util::{SinkExt, StreamExt};
use openremote_relay::{
    CLOSE_REPLACED, CLOSE_RESTART, CLOSE_REVOKED, CLOSE_TOO_BIG, ConfigError, ConnectionTracker,
    LimitError, MAX_GUEST_PACKET_BYTES, RelayConfig, RelayState, constant_time_eq, guest_room_id,
    is_valid_guest_room, router, serve_with_listener, validate_frame_size,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Config and limit unit tests
// ---------------------------------------------------------------------------

#[test]
fn config_parses_env_and_cli_overrides_and_redacts_admin_token() {
    let mut env = HashMap::new();
    env.insert("OPENREMOTE_RELAY_BIND", "0.0.0.0:9090");
    env.insert("OPENREMOTE_RELAY_MAX_ROOMS", "200");
    env.insert("OPENREMOTE_RELAY_MAX_CLIENTS", "500");
    env.insert("OPENREMOTE_RELAY_MAX_CLIENTS_PER_IP", "12");
    env.insert("OPENREMOTE_RELAY_MAX_CLIENTS_PER_ROOM", "16");
    env.insert("OPENREMOTE_RELAY_MAX_FRAME_BYTES", "131072");
    env.insert("OPENREMOTE_RELAY_IDLE_TIMEOUT_SECS", "45");
    env.insert("OPENREMOTE_RELAY_ADMIN_TOKEN", "super-secret-admin");

    let cfg =
        RelayConfig::from_env_and_args(["--max-rooms", "250", "--idle-timeout-secs", "60"], |k| {
            env.get(k).map(|v| (*v).to_string())
        })
        .unwrap();
    assert_eq!(cfg.bind, "0.0.0.0:9090".parse::<SocketAddr>().unwrap());
    assert_eq!(cfg.max_rooms, 250);
    assert_eq!(cfg.max_clients, 500);
    assert_eq!(cfg.max_clients_per_ip, 12);
    assert_eq!(cfg.max_clients_per_room, 16);
    assert_eq!(cfg.max_frame_bytes, 131_072);
    assert_eq!(cfg.idle_timeout_secs, 60);
    assert_eq!(cfg.admin_token.as_deref(), Some("super-secret-admin"));

    let dbg = format!("{cfg:?}");
    assert!(dbg.contains("[REDACTED]"));
    assert!(!dbg.contains("super-secret-admin"));

    assert_eq!(
        RelayConfig::from_env_and_args(["--help"], |_| None),
        Err(ConfigError::HelpRequested)
    );
    assert_eq!(
        RelayConfig::from_env_and_args(["--version"], |_| None),
        Err(ConfigError::VersionRequested)
    );
    assert!(matches!(
        RelayConfig::from_env_and_args(["--bind", "not-an-addr"], |_| None),
        Err(ConfigError::InvalidBind(_))
    ));
    assert!(matches!(
        RelayConfig::from_env_and_args(["--max-frame-bytes", "10"], |_| None),
        Err(ConfigError::InvalidValue { .. })
    ));
    assert!(matches!(
        RelayConfig::from_env_and_args(["--unknown"], |_| None),
        Err(ConfigError::UnknownFlag(_))
    ));
}

#[test]
fn connection_tracker_enforces_global_and_per_ip_caps_and_cleans_up_on_drop() {
    let tracker = Arc::new(ConnectionTracker::new(3, 2));
    let ip_a = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
    let ip_b = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

    let p1 = tracker.try_acquire(ip_a).unwrap();
    let p2 = tracker.try_acquire(ip_a).unwrap();
    assert_eq!(p1.ip(), ip_a);
    assert_eq!(
        tracker.try_acquire(ip_a).err(),
        Some(LimitError::PerIpLimitReached { max: 2 })
    );

    let p3 = tracker.try_acquire(ip_b).unwrap();
    assert_eq!(tracker.active_clients(), 3);
    assert_eq!(
        tracker.try_acquire(ip_b).err(),
        Some(LimitError::MaxClientsReached { max: 3 })
    );

    drop(p1);
    drop(p2);
    assert_eq!(tracker.active_for_ip(ip_a), 0);
    assert_eq!(tracker.tracked_ips(), 1);
    drop(p3);
    assert_eq!(tracker.active_clients(), 0);
    assert_eq!(tracker.tracked_ips(), 0);

    assert!(validate_frame_size(64, 64).is_ok());
    assert_eq!(
        validate_frame_size(65, 64),
        Err(LimitError::FrameTooLarge { len: 65, max: 64 })
    );
    assert!(constant_time_eq(b"secret-a", b"secret-a"));
    assert!(!constant_time_eq(b"secret-a", b"secret-b"));
    assert!(!constant_time_eq(b"secret-a", b"secret-aa"));
}

// ---------------------------------------------------------------------------
// HTTP healthz and admin route tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn healthz_and_admin_auth_boundaries() {
    // Without admin_token, /admin/* is disabled (404) while /healthz is open.
    let no_admin = router(RelayState::new(RelayConfig::default()));
    let resp = no_admin
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["service"], "openremote-relay");

    let resp = no_admin
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/admin/stats")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // With admin_token, missing/wrong token returns 401; valid token works.
    let cfg = RelayConfig {
        admin_token: Some("adm-secret-token".to_string()),
        ..RelayConfig::default()
    };
    let app = router(RelayState::new(cfg));

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/admin/stats")
                .header(header::AUTHORIZATION, "Bearer wrong")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let dev_id = Uuid::new_v4();
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/admin/devices")
                .header(header::AUTHORIZATION, "Bearer adm-secret-token")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "account_id": "acct-1",
                        "device_id": dev_id,
                        "credential": "dev-cred-raw-secret"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/admin/stats")
                .header(header::AUTHORIZATION, "Bearer adm-secret-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let stats_bytes = to_bytes(resp.into_body(), 4096).await.unwrap();
    let stats_text = String::from_utf8(stats_bytes.to_vec()).unwrap();
    assert!(!stats_text.contains("dev-cred-raw-secret"));
    assert!(!stats_text.contains("acct-1"));
    let stats: Value = serde_json::from_str(&stats_text).unwrap();
    assert_eq!(stats["registered_devices"], 1);
}

// ---------------------------------------------------------------------------
// Loopback WebSocket integration tests (Cloud Noise Mesh + Guest QR Pairing)
// ---------------------------------------------------------------------------

async fn spawn_relay(config: RelayConfig) -> (SocketAddr, RelayState, oneshot::Sender<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = RelayState::new(config);
    let (tx, rx) = oneshot::channel::<()>();
    let srv_state = state.clone();
    tokio::spawn(async move {
        let _ = serve_with_listener(listener, srv_state, async move {
            let _ = rx.await;
        })
        .await;
    });
    (addr, state, tx)
}

async fn connect_mesh(
    addr: SocketAddr,
    credential: &str,
    via_subprotocol: bool,
) -> tokio_tungstenite::WebSocketStream<TcpStream> {
    let url = format!("ws://{addr}/v1/openremote/relay");
    let mut req = url.into_client_request().unwrap();
    if via_subprotocol {
        req.headers_mut().insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            format!("cred.{credential}").parse().unwrap(),
        );
    } else {
        req.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {credential}").parse().unwrap(),
        );
    }
    let stream = TcpStream::connect(addr).await.unwrap();
    let (ws, resp) = client_async(req, stream).await.unwrap();
    if via_subprotocol {
        assert_eq!(
            resp.headers()
                .get(header::SEC_WEBSOCKET_PROTOCOL)
                .and_then(|v| v.to_str().ok()),
            Some(format!("cred.{credential}").as_str())
        );
    }
    ws
}

async fn next_json(ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>) -> Value {
    let msg = tokio::time::timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("timed out waiting for ws json")
        .expect("stream ended")
        .expect("ws error");
    match msg {
        Message::Text(t) => serde_json::from_str(t.as_str()).unwrap(),
        other => panic!("expected text json, got {other:?}"),
    }
}

#[tokio::test]
async fn mesh_forwards_opaque_frames_enforces_isolation_frame_cap_and_revocation() {
    let cfg = RelayConfig {
        max_frame_bytes: 128,
        max_rooms: 4,
        max_clients: 16,
        max_clients_per_ip: 16,
        ..RelayConfig::default()
    };
    let (addr, state, shutdown_tx) = spawn_relay(cfg).await;

    let dev_a = Uuid::new_v4();
    let dev_b = Uuid::new_v4();
    let dev_c = Uuid::new_v4();
    state
        .register_device("acct-alpha", dev_a, "cred-a")
        .unwrap();
    state
        .register_device("acct-alpha", dev_b, "cred-b")
        .unwrap();
    state.register_device("acct-beta", dev_c, "cred-c").unwrap();

    // Device A via Authorization Bearer, Device B via browser subprotocol.
    let mut ws_a = connect_mesh(addr, "cred-a", false).await;
    let hello_a = next_json(&mut ws_a).await;
    assert_eq!(hello_a["type"], "hello");
    assert_eq!(hello_a["max_frame"], 128);

    let mut ws_b = connect_mesh(addr, "cred-b", true).await;
    let hello_b = next_json(&mut ws_b).await;
    assert_eq!(hello_b["type"], "hello");
    assert_eq!(hello_b["online"], json!([dev_a.to_string()]));

    let presence_a = next_json(&mut ws_a).await;
    assert_eq!(presence_a["type"], "presence");
    assert_eq!(presence_a["device_id"], dev_b.to_string());
    assert_eq!(presence_a["online"], true);

    // Ping/pong works.
    ws_a.send(Message::Text(r#"{"type":"ping"}"#.into()))
        .await
        .unwrap();
    assert_eq!(next_json(&mut ws_a).await["type"], "pong");

    // Forward opaque binary Noise payload from A -> B; header swaps to src A.
    let opaque_noise = b"opaque-noise-ciphertext-bytes-1234";
    let mut out_frame = dev_b.as_bytes().to_vec();
    out_frame.extend_from_slice(opaque_noise);
    ws_a.send(Message::Binary(out_frame.into())).await.unwrap();

    let received = tokio::time::timeout(Duration::from_secs(3), ws_b.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let Message::Binary(bin) = received else {
        panic!("expected binary frame");
    };
    assert_eq!(&bin[..16], dev_a.as_bytes());
    assert_eq!(&bin[16..], opaque_noise);

    // Cross-account isolation: Device C in acct-beta cannot reach Device B.
    let mut ws_c = connect_mesh(addr, "cred-c", false).await;
    let _hello_c = next_json(&mut ws_c).await;
    let mut cross_frame = dev_b.as_bytes().to_vec();
    cross_frame.extend_from_slice(b"nope");
    ws_c.send(Message::Binary(cross_frame.into()))
        .await
        .unwrap();
    let undeliv = next_json(&mut ws_c).await;
    assert_eq!(undeliv["type"], "undeliverable");
    assert_eq!(undeliv["peer"], dev_b.to_string());

    // Replacing Device A closes the old socket with CLOSE_REPLACED (4001).
    let mut ws_a2 = connect_mesh(addr, "cred-a", false).await;
    let _hello_a2 = next_json(&mut ws_a2).await;
    let old_close = tokio::time::timeout(Duration::from_secs(3), ws_a.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    match old_close {
        Message::Close(Some(frame)) => assert_eq!(u16::from(frame.code), CLOSE_REPLACED),
        other => panic!("expected CLOSE_REPLACED, got {other:?}"),
    }

    // Oversized binary frame (> 128B) closes with CLOSE_TOO_BIG (1009).
    let oversized = vec![0xAA; 129];
    ws_c.send(Message::Binary(oversized.into())).await.unwrap();
    let big_close = tokio::time::timeout(Duration::from_secs(3), ws_c.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    match big_close {
        Message::Close(Some(frame)) => assert_eq!(u16::from(frame.code), CLOSE_TOO_BIG),
        other => panic!("expected CLOSE_TOO_BIG, got {other:?}"),
    }
    assert!(state.stats().rejected_frames >= 1);

    // Revoking Device B sends revoked + CLOSE_REVOKED (4003).
    assert!(state.revoke_device(dev_b));
    let revoked_msg = next_json(&mut ws_b).await;
    assert_eq!(revoked_msg["type"], "revoked");
    let revoked_close = tokio::time::timeout(Duration::from_secs(3), ws_b.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    match revoked_close {
        Message::Close(Some(frame)) => assert_eq!(u16::from(frame.code), CLOSE_REVOKED),
        other => panic!("expected CLOSE_REVOKED, got {other:?}"),
    }

    // Graceful shutdown sends CLOSE_RESTART (1012) to remaining sockets.
    let _ = shutdown_tx.send(());
    loop {
        match tokio::time::timeout(Duration::from_secs(3), ws_a2.next())
            .await
            .unwrap()
        {
            Some(Ok(Message::Text(_))) => continue,
            Some(Ok(Message::Close(Some(frame)))) => {
                assert_eq!(u16::from(frame.code), CLOSE_RESTART);
                break;
            }
            other => panic!("expected CLOSE_RESTART on shutdown, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn per_ip_and_room_limits_reject_excess_connections() {
    let cfg = RelayConfig {
        max_rooms: 1,
        max_clients: 10,
        max_clients_per_ip: 2,
        ..RelayConfig::default()
    };
    let (addr, state, shutdown_tx) = spawn_relay(cfg).await;

    let d1 = Uuid::new_v4();
    let d2 = Uuid::new_v4();
    let d3 = Uuid::new_v4();
    let d_other = Uuid::new_v4();
    state.register_device("acct-1", d1, "c1").unwrap();
    state.register_device("acct-1", d2, "c2").unwrap();
    state.register_device("acct-1", d3, "c3").unwrap();
    state.register_device("acct-2", d_other, "c-other").unwrap();

    let mut ws1 = connect_mesh(addr, "c1", false).await;
    let _ = next_json(&mut ws1).await;

    // Second account exceeds max_rooms = 1 -> HTTP 503.
    let status_room = ws_handshake_status(addr, "/v1/openremote/relay", "c-other").await;
    assert_eq!(status_room, 503);

    // Second socket in acct-1 succeeds (reaches per-IP cap = 2).
    let mut ws2 = connect_mesh(addr, "c2", false).await;
    let _ = next_json(&mut ws2).await;

    // Third socket from 127.0.0.1 hits per-IP limit -> HTTP 429.
    let status_ip = ws_handshake_status(addr, "/v1/openremote/relay", "c3").await;
    assert_eq!(status_ip, 429);

    let _ = shutdown_tx.send(());
}

#[tokio::test]
async fn guest_qr_relay_verifies_room_secret_and_bridges_opaque_packets() {
    let (addr, state, shutdown_tx) = spawn_relay(RelayConfig::default()).await;

    let host_secret = [0x42u8; 32];
    let room = guest_room_id(&host_secret);
    assert!(is_valid_guest_room(&room));

    // Wrong host secret cannot claim the room (401).
    let wrong_secret = URL_SAFE_NO_PAD.encode([0x99u8; 32]);
    let status = ws_handshake_status(
        addr,
        &format!("/v1/openremote/g/{room}/host"),
        &wrong_secret,
    )
    .await;
    assert_eq!(status, 401);

    // Offline room returns 404.
    let (status_off, _) = http_post_raw(addr, &format!("/v1/openremote/g/{room}"), b"hello").await;
    assert_eq!(status_off, 404);

    // Oversized guest packet (> 2048 bytes) rejected with 413.
    let too_big = vec![0x55u8; MAX_GUEST_PACKET_BYTES + 1];
    let (status_big, _) = http_post_raw(addr, &format!("/v1/openremote/g/{room}"), &too_big).await;
    assert_eq!(status_big, 413);

    // Valid host opens WS and receives `guest-v1`.
    let mut req = format!("ws://{addr}/v1/openremote/g/{room}/host")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        header::AUTHORIZATION,
        format!("Bearer {}", URL_SAFE_NO_PAD.encode(host_secret))
            .parse()
            .unwrap(),
    );
    let stream = TcpStream::connect(addr).await.unwrap();
    let (mut host_ws, _) = client_async(req, stream).await.unwrap();
    let hello = tokio::time::timeout(Duration::from_secs(3), host_ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(hello, Message::Text("guest-v1".into()));

    let opaque_req = br#"{"key":"invite","nonce":"abc","ciphertext":"opaque-gcm-req"}"#;
    let opaque_resp = br#"{"nonce":"def","ciphertext":"opaque-gcm-reply"}"#;

    let guest_path = format!("/v1/openremote/g/{room}");
    let client_task =
        tokio::spawn(async move { http_post_raw(addr, &guest_path, opaque_req).await });

    let forwarded = tokio::time::timeout(Duration::from_secs(3), host_ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(forwarded, Message::Binary(opaque_req.to_vec().into()));
    host_ws
        .send(Message::Binary(opaque_resp.to_vec().into()))
        .await
        .unwrap();

    let (status_ok, reply_body) = client_task.await.unwrap();
    assert_eq!(status_ok, 200);
    assert_eq!(reply_body, opaque_resp);
    assert_eq!(state.stats().guest_exchanges, 1);

    let _ = shutdown_tx.send(());
}

async fn ws_handshake_status(addr: SocketAddr, path: &str, token: &str) -> u16 {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n\
         Authorization: Bearer {token}\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    let text = String::from_utf8_lossy(&buf[..n]);
    text.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0)
}

async fn http_post_raw(addr: SocketAddr, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Content-Type: application/octet-stream\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut raw))
        .await
        .unwrap()
        .unwrap();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let header_str = String::from_utf8_lossy(&raw[..split]);
    let status = header_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    let resp_body = if split + 4 <= raw.len() {
        raw[split + 4..].to_vec()
    } else {
        Vec::new()
    };
    (status, resp_body)
}
