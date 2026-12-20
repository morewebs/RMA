# Daemon features hub

A daemon feature joins the daemon from its own module in
`daemon/crates/openremote-daemon/src/features/`, without editing the shared
files (`app.rs`, `http.rs`, `openapi.rs`, `lib.rs`). The hub in
`features/mod.rs` builds every feature once in `App::assemble`, serves their
routes through one router, starts their background loops where the daemon's
other loops start, and adds their paths to `GET /openapi.json`.

The console side of a feature lives in `src/features/<id>/` (see
[feature-views.md](feature-views.md) and
[feature-settings.md](feature-settings.md)). Use the same id on both sides.

## Adding a feature

1. Write `features/<id>.rs` (use underscores in the module name if the id has
   a `-`), or a `features/<id>/` folder for a larger one. Domain logic that
   needs no HTTP or `App` goes in its own crate,
   `daemon/crates/openremote-<feature>`, with its own tests (the model is
   `openremote-bots`).
2. Add two lines to `features/mod.rs`: `mod <id>;` beside the other modules,
   and `<id>::REGISTRATION,` in `REGISTRY`.

That is all. `features/test_feature.rs` is a complete example that uses every
part of the hub.

## The module

```rust
use axum::{Json, Router, extract::State, routing::get};
use serde_json::{Value, json};

use super::{FeatureContext, Mounted, OpenApiPart, Registration};

pub const REGISTRATION: Registration = Registration {
    id: "pulse",
    mount,
    openapi,
};

#[derive(Clone)]
struct PulseState {
    ctx: FeatureContext,
}

fn mount(ctx: FeatureContext) -> Mounted {
    let state = PulseState { ctx };
    let polling = state.clone();
    Mounted::new()
        .routes(
            Router::new()
                .route("/pulse", get(list))
                .with_state(state),
        )
        .background("poll", move || async move {
            loop {
                // ... refresh, then polling.ctx.notify_data_changed("pulse", None)
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        })
}

async fn list(State(state): State<PulseState>) -> Json<Value> {
    Json(json!({ "items": [] }))
}

fn openapi() -> OpenApiPart {
    OpenApiPart {
        paths: json!({ "/pulse": { "get": { "operationId": "listPulse", "responses": { "200": { "description": "Items" } } } } }),
        schemas: json!({}),
    }
}
```

| Part | Rule |
|---|---|
| `id` | Lowercase letters, digits and `-`, starting with a letter, at most 40 characters. It names the feature's folder and its secrets, so it never changes once shipped. A bad or repeated id is left out with a warning, and the hub's test fails. |
| `mount` | `fn(FeatureContext) -> Mounted`. Called once, in `App::assemble`, outside any request and possibly outside a Tokio runtime. Keep it cheap: read files lazily and leave slow work to a loop. |
| `openapi` | `fn() -> OpenApiPart` with `paths` and `schemas` objects in the shapes `openapi.rs` uses. Every path needs a unique `operationId`, and every `$ref` must resolve: the OpenAPI spec test checks both. Use `OpenApiPart::none` for a feature with no routes. |

`Mounted` collects what the feature hands the hub:

- `.routes(router)`: a `Router` over the feature's own state (`.with_state(s)` already applied). The usual shape.
- `.app_routes(router)`: a `Router<Arc<App>>` for handlers that need the whole daemon (chats, the store, the supervisor). Prefer `.routes` so the feature's reach stays small.
- `.background(name, || async { ... })`: a loop started once by `Features::spawn` and aborted when the daemon's state drops. It should hold the feature's own state, never an `Arc<App>`, or the daemon's state can't drop. Its name is listed by `GET /features`.

Two features must not serve the same path and method: axum refuses overlapping
routes when the router is built, and the HTTP tests build it.

## The context

`FeatureContext` is all a feature is given:

| Method | What it does |
|---|---|
| `id()` | The registered id. |
| `dir()` | `<data_dir>/features/<id>` (`~/.openremote/features/<id>`). Not created until something is written. |
| `ensure_dir()` | Creates that folder, readable only by this user. |
| `path(rel)` | A path inside the folder. `rel` is plain names joined by `/` (letters, digits, `.`, `_`, `-`); anything that could leave the folder is refused. |
| `create_private_dir(rel)` | Creates a private folder inside it. |
| `write_private(rel, bytes)` | Writes a file atomically, owner-only, creating folders on the way (`openremote_core::fsx`). |
| `read(rel)` | Reads a file; `None` when it is not there. |
| `secrets()` | The feature's secrets (below). |
| `notify_data_changed(kind, id)` | Tells open consoles that something changed, as `App::notify_data_changed` does (`event: data_changed` on `GET /stream`, coalesced at 1 Hz). Start `kind` with the feature id, for example `"pulse"` or `"pulse.alerts"`. |

## Secrets

Feature secrets live in the daemon's existing encrypted store
(`FileSecretStore`, `bots-secrets.json`: AES-256-GCM per entry, the key in
`vault.key` or `OPENREMOTE_KEY_ENCRYPTION_KEY`). The hub shares the Bots'
instance, so one lock covers every writer. Each secret is filed under
`rma/features/<id>/<name>`, and a feature only reaches its own.

| Method | What it does |
|---|---|
| `set(name, value)` | Stores or replaces a value and adds it to the redactor that keeps secrets out of logs and transcripts. An empty value is refused. |
| `is_set(name)` | Whether a value is stored. Reads only the list of names. |
| `names()` | The names this feature has stored, never values. |
| `get(name)` | The value, as a `FeatureSecret`, for the daemon's own use (calling a service with it). |
| `delete(name)` | Removes it; `true` when one was stored. |

`name` is 1 to 64 lowercase letters, digits, `.`, `_` or `-`.

A route may say whether a secret is set; it never sends the value back.
`FeatureSecret` has no `Serialize`, and its `Debug` and `Display` print
`<hidden>`, so the value is only reachable through `expose()` at the one place
it is used. Never log it and never pass it into an App's environment. The
Bots' console routes list every name in the shared store (never a value), so
feature secret names show there too.

## Who can reach a feature's routes

Every feature route is console-only by default: it sits behind the daemon's
Bearer token like the console's other routes. The hub's router is also merged
into the peer router, where `peer_gate` refuses any route without a row in
`PEER_ROUTES` (`http.rs`), so another of the user's devices reaches nothing
until a row is added. A feature that a phone or another Machine needs adds
its rows to `PEER_ROUTES` with a tier, and updates
[cloud-trust-model.md](cloud-trust-model.md) in the same commit, reviewed row
by row. QR pairing has its own allowlist in `guest/workspace.rs` and reaches no
feature route.

## GET /features

Console-only. Lists the mounted features in registry order:

```json
{ "features": [ { "id": "pulse", "loops": ["poll"] } ] }
```

## Tests

`features/tests.rs` assembles a real `App` with the test-only feature
(`hub-probe`, registered only in test builds) and checks that its routes need
the token, that the peer router refuses them, that it writes inside its own
folder, that its secret is stored encrypted and never sent back, that
`data_changed` fires, that its loop starts and stops with the hub, and that
its paths join the OpenAPI document. A feature's own tests can drive its
routes the same way: `crate::http::router(app).oneshot(request)`.
