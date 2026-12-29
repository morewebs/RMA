# Self-Hosting `openremote-relay` and Docker Deployment

`openremote-relay` is a standalone, zero-knowledge WebSocket and HTTP relay for
OpenRemote. It forwards opaque end-to-end encrypted Noise frames between your
machines and bridges account-free Guest QR pairing packets without storing
messages, logging payloads, or ever learning pairing or encryption keys.

## Zero-Knowledge Guarantees

- **No plaintext access**: Cloud mesh devices encrypt every RPC and transcript
  frame end to end with Noise KK (`openremote-noise`). The relay inspects only
  the 16-byte destination device UUID prefix to route frames inside the same
  account room.
- **No message persistence**: All routing state lives strictly in memory. When
  the relay restarts, active sockets receive WebSocket close code `1012` and
  reconnect automatically.
- **Guest QR pairing privacy**: The host authenticates room ownership by proving
  knowledge of a 32-byte host secret whose truncated SHA-256 matches the 22-char
  room id (`/v1/openremote/g/{room}/host`). The invite secret never leaves the
  browser URL `#` fragment and never reaches the relay.
- **Strict resource ceilings**: Global client caps, per-IP socket limits, room
  caps, binary frame ceilings (`1009` on overflow), bounded outbound queues, and
  idle timeouts protect small VPS hosts from memory exhaustion.

## Quick Start with Docker Compose

Build and start the relay and daemon stack from the repository root:

```sh
docker compose -f docker/docker-compose.yml up -d --build
```

Verify the relay health endpoint on loopback:

```sh
curl -fsS http://127.0.0.1:8787/healthz
```

Expected response:

```json
{"protocol":1,"service":"openremote-relay","status":"ok"}
```

To enroll the containerized daemon before starting `agent` mode:

```sh
docker compose -f docker/docker-compose.yml run --rm daemon enroll <install-code>
docker compose -f docker/docker-compose.yml up -d daemon
```

## Multi-Arch Container Builds

Both `docker/Dockerfile.relay` and `docker/Dockerfile.daemon` are multi-stage,
non-root builds targeting `linux/amd64` and `linux/arm64`:

```sh
docker buildx build --platform linux/amd64,linux/arm64 -f docker/Dockerfile.relay -t openremote-relay:latest .
docker buildx build --platform linux/amd64,linux/arm64 -f docker/Dockerfile.daemon -t openremote-daemon:latest .
```

## Configuration Reference

All options can be passed via environment variables or CLI flags (CLI flags
override environment variables).

| Environment Variable | CLI Flag | Default | Purpose |
| --- | --- | --- | --- |
| `OPENREMOTE_RELAY_BIND` | `--bind` | `127.0.0.1:8787` | Socket address to bind (`0.0.0.0:8787` inside containers). |
| `OPENREMOTE_RELAY_MAX_ROOMS` | `--max-rooms` | `1024` | Max concurrent active mesh + guest rooms. |
| `OPENREMOTE_RELAY_MAX_CLIENTS` | `--max-clients` | `4096` | Max concurrent WebSocket connections globally. |
| `OPENREMOTE_RELAY_MAX_CLIENTS_PER_IP` | `--max-clients-per-ip` | `64` | Max concurrent WebSocket connections per peer IP. |
| `OPENREMOTE_RELAY_MAX_CLIENTS_PER_ROOM` | `--max-clients-per-room` | `64` | Max concurrent devices in a single account room. |
| `OPENREMOTE_RELAY_MAX_FRAME_BYTES` | `--max-frame-bytes` | `65552` | Max binary frame bytes (`16` byte UUID + `65536` byte Noise frame). |
| `OPENREMOTE_RELAY_IDLE_TIMEOUT_SECS` | `--idle-timeout-secs` | `90` | Seconds before an idle WebSocket is closed (`4008`). |
| `OPENREMOTE_RELAY_ADMIN_TOKEN` | `--admin-token` | unset | Enables `/admin/devices` and `/admin/stats` (disabled by default; prefer env var over CLI flag). |

## Pointing OpenRemote Clients at Your Relay

Always serve your self-hosted relay behind HTTPS/WSS, for example
`https://relay.example.com`. For guest pairing, OpenRemote rejects plain
`http://` addresses outside loopback (`127.0.0.1` / `[::1]`).

Set these on `openremote-daemon`:

- **Guest QR pairing**: `OPENREMOTE_GUEST_API=https://relay.example.com/v1/openremote`.
- **Self-hosted Cloud stack**: `OPENREMOTE_CLOUD_API` (for example
  `https://cloud.example.com/v1/openremote`) and `OPENREMOTE_AUTH_ISSUER`.

There is no setting for the Cloud relay's address alone. The daemon takes it
from `OPENREMOTE_CLOUD_API`: the same address with `/relay` after it, over
`wss://`. Let your reverse proxy send `/v1/openremote/relay` on that host to the
relay.

## Reverse-Proxy TLS Examples

### Caddy (Automatic HTTPS)

```caddyfile
relay.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

Caddy proxies HTTP/1.1 WebSocket upgrades (`Upgrade` / `Connection`) and
automatic Let's Encrypt TLS certificates out of the box.

### Nginx

```nginx
server {
    listen 443 ssl http2;
    server_name relay.example.com;

    ssl_certificate     /etc/letsencrypt/live/relay.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/relay.example.com/privkey.pem;

    location / {
        proxy_pass http://127.0.0.1:8787;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_read_timeout 120s;
        proxy_send_timeout 120s;
        client_max_body_size 128k;
    }
}
```

## Endpoints Summary

| Route | Purpose |
| --- | --- |
| `GET /healthz` | Open healthcheck returning `{"status":"ok","service":"openremote-relay","protocol":1}`. |
| `GET /v1/openremote/relay` | Authenticated Noise mesh WebSocket (`Authorization: Bearer` or `Sec-WebSocket-Protocol: cred.<token>`). |
| `GET /v1/openremote/g/{room}/host` | Guest QR host WebSocket verified against `SHA-256(secret)[..16] == room`. |
| `POST /v1/openremote/g/{room}` | Opaque encrypted Guest QR request/reply exchange (`<= 2048` bytes, `no-store`). |
| `POST /admin/devices` | Register/update device credential hash (requires `OPENREMOTE_RELAY_ADMIN_TOKEN`). |
| `DELETE /admin/devices/{id}` | Revoke device and close active socket with `4003` (requires admin token). |
| `GET /admin/stats` | Non-sensitive aggregate counters only (requires admin token). |
