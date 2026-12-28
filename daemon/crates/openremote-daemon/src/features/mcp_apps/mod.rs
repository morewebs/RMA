//! The apps that use RMA through `rma-mcp` on this computer, and what the
//! user lets each of them do.
//!
//! `rma-mcp` says which app started it and what its setup asks for before
//! every call ([`Apps::ask`]). A new app waits until the user allows it here,
//! on another device of their account, or with `rma-cli mcp-app allow`. RMA
//! adds no limit of its own: the user picks the permissions.
//!
//! The name is the app's own word, and any program that runs as this user can
//! read RMA's token and skip `rma-mcp`. This is the user's say over the apps
//! they connect, not a wall against a hostile program (docs/mcp-apps.md).

use std::sync::{Arc, Mutex, MutexGuard};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{FeatureContext, Mounted, Registration};

mod openapi;
#[cfg(test)]
mod tests;

const FILE: &str = "apps.json";
/// What `data_changed` calls a change of the list.
const CHANGED: &str = "mcp_apps";
const NAME_MOST: usize = 80;
const UNNAMED: &str = "An app that gives no name";
/// Names come from outside, so the list has an end.
const APPS_MOST: usize = 100;
/// How exact "last used" is. Not every call is worth a write to disk.
const SEEN_STEP_MS: i64 = 10 * 60 * 1000;

/// Every permission, in the order people read them. `rma-mcp` enforces them
/// (`openremote-cli/src/mcp/policy.rs`) and knows them by the same ids.
const PERMISSIONS: &[(&str, &str)] = &[
    ("machines:read", "See your computers, Apps and projects"),
    ("chats:read", "Read your chats"),
    ("chats:create", "Start chats"),
    ("chats:prompt", "Send messages to chats"),
    ("chats:control", "Stop, change and delete chats"),
    (
        "chats:permissions",
        "Choose how much chats may do without asking",
    ),
    (
        "approvals:answer",
        "Answer permission requests and questions for you",
    ),
    ("cli:read", "See everything else in RMA"),
    (
        "cli:write",
        "Change everything else in RMA, such as bots and automations",
    ),
    (
        "cli:control",
        "Manage RMA itself, such as plugins and sign-ins",
    ),
];

pub(super) const REGISTRATION: Registration = Registration {
    id: "mcp-apps",
    mount: |ctx| {
        Mounted::new().routes(
            Router::new()
                .route("/mcp-apps", get(list))
                .route("/mcp-apps/ask", post(ask))
                .route("/mcp-apps/{id}", put(decide).delete(remove))
                .with_state(Arc::new(Apps::open(ctx))),
        )
    },
    openapi: openapi::part,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Standing {
    Waiting,
    Allowed,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct McpApp {
    id: String,
    /// What the app calls itself.
    name: String,
    state: Standing,
    /// What its setup has asked for so far.
    asked: Vec<String>,
    /// What the user allowed. Empty unless `state` is allowed.
    granted: Vec<String>,
    first_seen: i64,
    last_seen: i64,
}

struct Refusal(StatusCode, &'static str, String);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.2, "code": self.1}))).into_response()
    }
}

fn gone() -> Refusal {
    Refusal(
        StatusCode::NOT_FOUND,
        "not_found",
        "That app is no longer in the list.".into(),
    )
}

struct Apps {
    ctx: FeatureContext,
    list: Mutex<Vec<McpApp>>,
}

impl Apps {
    /// A list that cannot be read is an empty one: every app asks again.
    fn open(ctx: FeatureContext) -> Self {
        let list = match ctx.read(FILE) {
            Ok(None) => Vec::new(),
            Ok(Some(raw)) => serde_json::from_slice(&raw).unwrap_or_else(|e| {
                crate::shutdown::note(&format!(
                    "warning: apps that use rma-mcp have to be allowed again: {e}"
                ));
                Vec::new()
            }),
            Err(e) => {
                crate::shutdown::note(&format!(
                    "warning: apps that use rma-mcp have to be allowed again: {e}"
                ));
                Vec::new()
            }
        };
        Self {
            ctx,
            list: Mutex::new(list),
        }
    }

    fn list(&self) -> MutexGuard<'_, Vec<McpApp>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the list, on disk first: what could not be saved did not
    /// happen, or a restart would bring back a permission taken away.
    fn change<T>(
        &self,
        work: impl FnOnce(&mut Vec<McpApp>) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let mut list = self.list();
        let mut next = list.clone();
        let answer = work(&mut next)?;
        if *list != next {
            serde_json::to_vec_pretty(&next)
                .map_err(std::io::Error::other)
                .and_then(|json| self.ctx.write_private(FILE, &json))
                .map_err(|e| {
                    Refusal(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "not_saved",
                        format!("RMA could not save this: {e}"),
                    )
                })?;
            *list = next;
            drop(list);
            self.ctx.notify_data_changed(CHANGED, None);
        }
        Ok(answer)
    }

    /// An app is about to use RMA: what it may do now. One that is new, or
    /// was removed, waits for the user.
    fn ask(&self, name: &str, asked: &[String], now: i64) -> Result<McpApp, Refusal> {
        let name = shown_name(name);
        let asked = known(asked);
        self.change(|list| {
            if let Some(app) = list.iter_mut().find(|app| app.name == name) {
                // Two setups of one app may ask for different things.
                let all: Vec<String> = [app.asked.as_slice(), &asked].concat();
                app.asked = known(&all);
                if now - app.last_seen >= SEEN_STEP_MS {
                    app.last_seen = now;
                }
                return Ok(app.clone());
            }
            if list.len() >= APPS_MOST {
                let oldest = list
                    .iter()
                    .enumerate()
                    .filter(|(_, app)| app.state == Standing::Waiting)
                    .min_by_key(|(_, app)| app.last_seen)
                    .map(|(at, _)| at)
                    .ok_or_else(|| {
                        Refusal(
                            StatusCode::CONFLICT,
                            "too_many_apps",
                            "Too many apps are connected to RMA. Remove one in Settings.".into(),
                        )
                    })?;
                list.remove(oldest);
            }
            let app = McpApp {
                id: uuid::Uuid::new_v4().to_string(),
                name,
                state: Standing::Waiting,
                asked,
                granted: Vec::new(),
                first_seen: now,
                last_seen: now,
            };
            list.push(app.clone());
            Ok(app)
        })
    }

    fn decide(&self, id: &str, decision: Decision) -> Result<McpApp, Refusal> {
        self.change(|list| {
            let app = list.iter_mut().find(|app| app.id == id).ok_or_else(gone)?;
            let (state, granted) = match decision {
                Decision::Refused => (Standing::Refused, Vec::new()),
                Decision::Allowed { granted } => {
                    if let Some(other) = granted.iter().find(|p| !app.asked.contains(p)) {
                        return Err(Refusal(
                            StatusCode::BAD_REQUEST,
                            "not_asked",
                            format!("{} did not ask for '{other}'.", app.name),
                        ));
                    }
                    if granted.is_empty() {
                        return Err(Refusal(
                            StatusCode::BAD_REQUEST,
                            "nothing_granted",
                            "Turn on at least one permission, or don't allow the app.".into(),
                        ));
                    }
                    (Standing::Allowed, known(&granted))
                }
            };
            app.state = state;
            app.granted = granted;
            Ok(app.clone())
        })
    }

    fn remove(&self, id: &str) -> Result<(), Refusal> {
        self.change(|list| {
            let at = list.iter().position(|app| app.id == id).ok_or_else(gone)?;
            list.remove(at);
            Ok(())
        })
    }
}

/// The permissions RMA knows among `ids`, once each and in its own order.
fn known(ids: &[String]) -> Vec<String> {
    PERMISSIONS
        .iter()
        .filter(|(id, _)| ids.iter().any(|asked| asked == id))
        .map(|(id, _)| (*id).to_string())
        .collect()
}

/// The app's name as one short line. Nothing in it can turn the text around
/// it or hide a part of itself.
fn shown_name(raw: &str) -> String {
    let plain: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(*c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .collect();
    let name: String = plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(NAME_MOST)
        .collect();
    match name.trim() {
        "" => UNNAMED.to_string(),
        name => name.to_string(),
    }
}

async fn list(State(apps): State<Arc<Apps>>) -> Json<Value> {
    let permissions: Vec<Value> = PERMISSIONS
        .iter()
        .map(|(id, label)| json!({"id": id, "label": label}))
        .collect();
    let mut shown = apps.list().clone();
    // Who waits comes first, then the ones used last.
    shown.sort_by_key(|app| {
        (
            app.state != Standing::Waiting,
            std::cmp::Reverse(app.last_seen),
        )
    });
    Json(json!({"permissions": permissions, "apps": shown}))
}

#[derive(Deserialize)]
struct Asking {
    #[serde(default)]
    name: String,
    permissions: Vec<String>,
}

async fn ask(
    State(apps): State<Arc<Apps>>,
    Json(asking): Json<Asking>,
) -> Result<Json<McpApp>, Refusal> {
    let now = openremote_core::now_ms();
    apps.ask(&asking.name, &asking.permissions, now).map(Json)
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Decision {
    Allowed { granted: Vec<String> },
    Refused,
}

async fn decide(
    State(apps): State<Arc<Apps>>,
    Path(id): Path<String>,
    Json(decision): Json<Decision>,
) -> Result<Json<McpApp>, Refusal> {
    apps.decide(&id, decision).map(Json)
}

async fn remove(
    State(apps): State<Arc<Apps>>,
    Path(id): Path<String>,
) -> Result<StatusCode, Refusal> {
    apps.remove(&id).map(|()| StatusCode::NO_CONTENT)
}
