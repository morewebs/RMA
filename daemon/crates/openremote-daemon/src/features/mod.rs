//! The features hub: where the daemon's feature modules join it.
//!
//! A feature is a module in this folder (with its domain logic in a crate
//! `openremote-<feature>` when it grows large) and one line in [`REGISTRY`].
//! The hub builds every feature once in `App::assemble`, serves their routes
//! through one [`Features::router`] that `http.rs` merges, starts their
//! background loops from one [`Features::spawn`], and adds their paths to
//! `GET /openapi.json` through [`openapi_paths`] and [`openapi_schemas`].
//!
//! Every feature route is console-only: it sits behind the daemon's Bearer
//! token, and another of the user's devices reaches it only through a row in
//! `PEER_ROUTES` (`http.rs`), reviewed with `docs/cloud-trust-model.md` in the
//! same change. See `docs/features-hub.md`.

use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex};

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use crate::app::App;

mod audit;
mod context;
pub(crate) mod files;
pub(crate) mod machine;
pub(crate) mod machine_mcp;
pub(crate) mod machine_setup;
pub(crate) mod mcp_apps;
pub(crate) mod moves;
pub(crate) mod recap;
pub(crate) mod shared_chats;
pub(crate) mod sites;
// A phone has no shell to open.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod terminals;

pub use context::{
    DataChangedFn, FeatureContext, FeatureSecret, FeatureSecrets, HubParts, SECRET_REF_PREFIX,
};

#[cfg(test)]
mod test_feature;
#[cfg(test)]
mod tests;

/// The folder under the data dir that holds one folder per feature.
pub const FEATURES_DIR: &str = "features";

/// Every feature on this daemon, one line each, in the order they mount.
/// A track adds its module above (`mod pulse;`) and its line here
/// (`pulse::REGISTRATION,`).
const REGISTRY: &[Registration] = &[
    recap::REGISTRATION,
    machine::REGISTRATION,
    machine_mcp::REGISTRATION,
    machine_setup::REGISTRATION,
    files::REGISTRATION,
    mcp_apps::REGISTRATION,
    moves::REGISTRATION,
    shared_chats::REGISTRATION,
    sites::REGISTRATION,
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    terminals::REGISTRATION,
];

/// Features that exist only in the daemon's own tests.
#[cfg(test)]
const TEST_REGISTRY: &[Registration] = &[test_feature::REGISTRATION];
#[cfg(not(test))]
const TEST_REGISTRY: &[Registration] = &[];

fn registry() -> impl Iterator<Item = &'static Registration> {
    REGISTRY.iter().chain(TEST_REGISTRY.iter())
}

/// One feature's entry in the hub.
#[derive(Clone, Copy)]
pub struct Registration {
    /// Lowercase letters, digits and `-`, starting with a letter, at most 40
    /// characters. Names the feature's folder (`<data_dir>/features/<id>`) and
    /// its secrets (`rma/features/<id>/<name>`), so it never changes once
    /// shipped.
    pub id: &'static str,
    /// Builds the feature's state, routes and loops from its context. Called
    /// once per daemon, in `App::assemble`, outside any request. Keep it
    /// cheap: read files lazily, and do slow work in a background loop.
    pub mount: fn(FeatureContext) -> Mounted,
    /// The OpenAPI paths and schemas for the feature's routes. Static, so the
    /// document builds without a running daemon.
    pub openapi: fn() -> OpenApiPart,
}

/// A feature's part of `GET /openapi.json`: objects keyed by path and by
/// schema name, in the shapes `openapi.rs` uses.
pub struct OpenApiPart {
    pub paths: Value,
    pub schemas: Value,
}

impl OpenApiPart {
    /// For a feature that serves no routes.
    pub fn none() -> Self {
        Self {
            paths: json!({}),
            schemas: json!({}),
        }
    }
}

/// A background loop: started once by [`Features::spawn`], aborted when the
/// daemon's state drops.
pub type FeatureLoop = Box<dyn FnOnce() -> BoxFuture<'static, ()> + Send>;

/// What a feature hands the hub when it mounts.
pub struct Mounted {
    routes: Router,
    app_routes: Router<Arc<App>>,
    loops: Vec<(&'static str, FeatureLoop)>,
}

impl Default for Mounted {
    fn default() -> Self {
        Self::new()
    }
}

impl Mounted {
    pub fn new() -> Self {
        Self {
            routes: Router::new(),
            app_routes: Router::new(),
            loops: Vec::new(),
        }
    }

    /// Routes over the feature's own state (`Router::new()...with_state(s)`).
    /// The usual shape.
    pub fn routes(mut self, router: Router) -> Self {
        self.routes = self.routes.merge(router);
        self
    }

    /// Routes whose handlers need the whole daemon (`State<Arc<App>>`), for a
    /// feature that reads chats or the store. Prefer [`Self::routes`].
    pub fn app_routes(mut self, router: Router<Arc<App>>) -> Self {
        self.app_routes = self.app_routes.merge(router);
        self
    }

    /// A loop to run in the background, named for logs. It holds the
    /// feature's own state, never the `App`, so dropping the daemon's state
    /// can end it.
    pub fn background<F, Fut>(mut self, name: &'static str, start: F) -> Self
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.loops.push((name, Box::new(move || Box::pin(start()))));
        self
    }
}

/// One mounted feature, as `GET /features` lists it.
#[derive(Clone, Debug, serde::Serialize)]
pub struct FeatureInfo {
    pub id: &'static str,
    /// The names of its background loops.
    pub loops: Vec<&'static str>,
}

/// Every mounted feature: built once in `App::assemble`, held on `App`.
pub struct Features {
    info: Arc<Vec<FeatureInfo>>,
    routes: Router,
    app_routes: Router<Arc<App>>,
    pending: StdMutex<Vec<FeatureLoop>>,
    running: StdMutex<Vec<tokio::task::AbortHandle>>,
}

impl Drop for Features {
    fn drop(&mut self) {
        let running = match self.running.get_mut() {
            Ok(list) => std::mem::take(list),
            Err(poisoned) => std::mem::take(poisoned.into_inner()),
        };
        for handle in running {
            handle.abort();
        }
    }
}

impl Features {
    /// Mounts every registered feature.
    pub fn new(parts: HubParts) -> Self {
        Self::mount_all(registry(), &parts)
    }

    fn mount_all<'a>(list: impl Iterator<Item = &'a Registration>, parts: &HubParts) -> Self {
        let mut info: Vec<FeatureInfo> = Vec::new();
        let mut routes = Router::new();
        let mut app_routes = Router::new();
        let mut pending = Vec::new();
        for reg in list {
            if let Err(why) = check_id(reg.id) {
                eprintln!("warning: feature not mounted: {why}");
                continue;
            }
            if info.iter().any(|f| f.id == reg.id) {
                eprintln!(
                    "warning: feature not mounted: '{}' is registered twice",
                    reg.id
                );
                continue;
            }
            let mounted = (reg.mount)(FeatureContext::new(reg.id, parts));
            routes = routes.merge(mounted.routes);
            app_routes = app_routes.merge(mounted.app_routes);
            let mut loops = Vec::new();
            for (name, start) in mounted.loops {
                loops.push(name);
                pending.push(start);
            }
            info.push(FeatureInfo { id: reg.id, loops });
        }
        Self {
            info: Arc::new(info),
            routes,
            app_routes,
            pending: StdMutex::new(pending),
            running: StdMutex::new(Vec::new()),
        }
    }

    /// The mounted features, in registry order.
    pub fn list(&self) -> &[FeatureInfo] {
        &self.info
    }

    /// The mounted features' ids, in registry order.
    pub fn ids(&self) -> Vec<&'static str> {
        self.info.iter().map(|f| f.id).collect()
    }

    /// Starts every feature's background loops. Called once where the
    /// daemon's other loops start (inside a Tokio runtime); a second call
    /// starts nothing. Returns how many loops it started.
    pub fn spawn(&self) -> usize {
        let pending = std::mem::take(&mut *crate::supervisor::lock_recovering(&self.pending));
        let mut running = crate::supervisor::lock_recovering(&self.running);
        let started = pending.len();
        for start in pending {
            running.push(tokio::spawn(start()).abort_handle());
        }
        started
    }

    /// How many background loops are still running.
    pub fn running_loops(&self) -> usize {
        crate::supervisor::lock_recovering(&self.running)
            .iter()
            .filter(|h| !h.is_finished())
            .count()
    }

    /// Every feature route plus `GET /features`, ready to merge into the
    /// console router (behind its Bearer auth) and into the peer router
    /// (where `PEER_ROUTES` refuses anything without a row).
    pub fn router(&self, app: &Arc<App>) -> Router {
        self.app_routes
            .clone()
            .with_state(Arc::clone(app))
            .merge(self.routes.clone())
            .merge(
                Router::new()
                    .route("/features", get(list_features))
                    .with_state(Arc::clone(&self.info)),
            )
    }
}

async fn list_features(State(info): State<Arc<Vec<FeatureInfo>>>) -> Json<Value> {
    Json(json!({ "features": *info }))
}

fn check_id(id: &str) -> Result<(), String> {
    let ok = (1..=40).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "'{id}' is not a feature id (lowercase letters, digits and '-', starting with a letter, at most 40)"
        ))
    }
}

/// The hub's own paths and every registered feature's, for `openapi.rs`.
pub fn openapi_paths() -> Value {
    let mut map = serde_json::Map::new();
    if let Value::Object(own) = hub_paths() {
        map.extend(own);
    }
    for reg in registry() {
        if let Value::Object(paths) = (reg.openapi)().paths {
            map.extend(paths);
        }
    }
    Value::Object(map)
}

/// The hub's own schemas and every registered feature's, for `openapi.rs`.
pub fn openapi_schemas() -> Value {
    let mut map = serde_json::Map::new();
    map.insert(
        "FeatureListResponse".to_string(),
        json!({
            "type": "object",
            "required": ["features"],
            "properties": {
                "features": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["id", "loops"],
                        "properties": {
                            "id": { "type": "string" },
                            "loops": { "type": "array", "items": { "type": "string" } }
                        }
                    }
                }
            }
        }),
    );
    for reg in registry() {
        if let Value::Object(schemas) = (reg.openapi)().schemas {
            map.extend(schemas);
        }
    }
    Value::Object(map)
}

fn hub_paths() -> Value {
    json!({
        "/features": {
            "get": {
                "operationId": "listFeatures",
                "tags": ["Features"],
                "summary": "The features mounted on this daemon, by id, with their background loops. Console-only.",
                "responses": {
                    "200": {
                        "description": "Mounted features in registry order",
                        "content": {
                            "application/json": {
                                "schema": { "$ref": "#/components/schemas/FeatureListResponse" }
                            }
                        }
                    }
                }
            }
        }
    })
}
