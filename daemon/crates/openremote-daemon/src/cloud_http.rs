//! Cloud mode's console-facing routes: sign in with moreweb, sign out, and
//! the state the Cloud area renders. Signing in happens in the system
//! browser; moreweb sends the browser back to `/cloud/callback` here.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use openremote_cloud::oauth::OAuthError;
use openremote_cloud::registry::RegistryError;
use openremote_cloud::{CloudError, MeshError, SignedIn};
use openremote_core::DeviceId;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::App;
use crate::features::machine_mcp::MachineMcp;

pub async fn view(State(app): State<Arc<App>>) -> Response {
    Json(app.cloud.view()).into_response()
}

#[derive(Deserialize, Default)]
pub struct SignInBody {
    /// Open the sign-in page in the system browser from here.
    #[serde(default)]
    open: bool,
    provider: Option<String>,
}

/// Starts a sign-in and hands back the page to open in the browser; with
/// `open`, this computer's default browser is opened on it too (the console
/// can't open one from inside its webview).
pub async fn sign_in(State(app): State<Arc<App>>, body: axum::body::Bytes) -> Response {
    let Some(port) = app.port.get().copied() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": "the daemon isn't listening yet"})),
        )
            .into_response();
    };
    let (mut url, sign_in_revision) = app.cloud.begin_signin(port);
    // An empty body is a plain start (no browser opened here).
    let body: SignInBody = serde_json::from_slice(&body).unwrap_or_default();
    if let Some(provider @ ("google" | "github" | "apple")) = body.provider.as_deref() {
        url.push_str("&provider=");
        url.push_str(provider);
    }
    let opened = body.open && open_browser(&url);
    Json(json!({"authorize_url": url, "opened": opened, "sign_in_revision": sign_in_revision}))
        .into_response()
}

#[derive(Deserialize)]
pub struct EmailStart {
    email: String,
}

#[derive(Deserialize)]
pub struct EmailVerify {
    id: String,
    code: String,
}

pub async fn email_start(State(app): State<Arc<App>>, Json(body): Json<EmailStart>) -> Response {
    match app.cloud.request_email_signin(&body.email).await {
        Ok(challenge) => ([(header::CACHE_CONTROL, "no-store")], Json(challenge)).into_response(),
        Err(e) => email_error(e),
    }
}

pub async fn email_verify(State(app): State<Arc<App>>, Json(body): Json<EmailVerify>) -> Response {
    match app.cloud.verify_email_signin(&body.id, &body.code).await {
        Ok(signed_in) if after_sign_in(&app, &signed_in) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(app.cloud.view()),
        )
            .into_response(),
        Ok(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Signed in, but older synced chats could not be removed. Sign in again to retry cleanup.",
        ),
        Err(e) => email_error(e),
    }
}

fn email_error(error: CloudError) -> Response {
    let status = match &error {
        CloudError::EmailSignIn { status, .. } => {
            StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_GATEWAY)
        }
        CloudError::EmailPhoneOnly => StatusCode::FORBIDDEN,
        CloudError::StaleSignIn => StatusCode::BAD_REQUEST,
        _ => StatusCode::BAD_GATEWAY,
    };
    match error {
        CloudError::EmailSignIn { .. } | CloudError::EmailPhoneOnly | CloudError::StaleSignIn => {
            json_error(status, &error.to_string())
        }
        _ => json_error(
            status,
            "Sign-in did not finish. Request a new code and try again.",
        ),
    }
}

/// Opens `url` in the default browser. Only ever the sign-in page this
/// daemon built itself, passed as one argument (never through a shell).
fn open_browser(url: &str) -> bool {
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // The browser is the user's: it stays open after OpenRemote quits.
    crate::shutdown::spawn_outside(&mut command).is_ok()
}

pub async fn cancel_sign_in(State(app): State<Arc<App>>) -> Response {
    app.cloud.cancel_signin();
    Json(app.cloud.view()).into_response()
}

/// Signs this device out. Its synced chats stay on this computer; they stop
/// syncing until it signs in again.
pub async fn sign_out(State(app): State<Arc<App>>) -> Response {
    match app.cloud.signout().await {
        Ok(()) => {
            MachineMcp::left_account(&app);
            Json(app.cloud.view()).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// The tab the browser is left on. It holds nothing from the sign-in.
fn page(status: StatusCode, title: &str, line: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title} · OpenRemote</title>\
         <style>body{{margin:0;min-height:100vh;display:grid;place-content:center;background:#0a0a0c;color:#eeeef0;\
         font:15px/1.6 system-ui,sans-serif;text-align:center}}h1{{font-size:20px;font-weight:600;margin:0 0 6px}}\
         p{{margin:0;color:#aaaab5}}footer{{margin-top:26px;font-size:13px;color:#6f6f7a}}\
         footer a{{color:#aaaab5;text-decoration:none}}footer a:hover{{color:#e3b7f4}}\
         </style></head><body><main><h1>{title}</h1><p>{line}</p></main>\
         <footer><a href=\"https://github.com/morewebs\" target=\"_blank\" rel=\"noopener noreferrer\">GitHub</a> · \
         <a href=\"https://t.me/iWebbIO\" target=\"_blank\" rel=\"noopener noreferrer\">Telegram</a> · \
         <a href=\"mailto:info@moreweb.space\">Contact us</a></footer></body></html>"
    );
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'",
            ),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response()
}

pub async fn callback(State(app): State<Arc<App>>, Query(q): Query<CallbackQuery>) -> Response {
    if q.error.is_some() {
        if !q
            .state
            .as_deref()
            .is_some_and(|state| app.cloud.cancel_browser_signin(state))
        {
            return page(
                StatusCode::BAD_REQUEST,
                "Sign-in no longer active",
                "Nothing changed. You can close this tab.",
            );
        }
        return page(
            StatusCode::OK,
            "Sign-in cancelled",
            "Nothing changed. You can close this tab.",
        );
    }
    let (Some(code), Some(state)) = (q.code, q.state) else {
        return page(
            StatusCode::BAD_REQUEST,
            "Sign-in didn't finish",
            "Go back to OpenRemote and try again.",
        );
    };
    match app.cloud.finish_signin(&code, &state).await {
        Ok(signed_in) => {
            // The credential is stored and this computer is in Cloud from here
            // on, so the loop that makes that true on the wire starts before
            // anything can send the person away: a page must never describe a
            // machine that is not in the state it claims.
            // The one call that makes an account switch safe, so it is not a
            // footnote: an earlier account's synced chats must be gone before
            // this one is announced. Purged on every sign-in rather than only
            // when the daemon happened to notice a previous account - a synced
            // copy is rebuilt from the account anyway, and the store is the
            // thing that knows what is on disk. A failure here stops the
            // announcement: the page below is the only place the person would
            // ever hear that another account's chats stayed behind.
            if !after_sign_in(&app, &signed_in) {
                return page(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Signed in, but not cleaned up",
                    &format!(
                        "OpenRemote Cloud is on for {}, but the chats an earlier account had copied here could not be removed. Nothing was deleted on any other device. Sign in again to retry the cleanup.",
                        escape(&signed_in.account.email)
                    ),
                );
            }
            page(
                StatusCode::OK,
                "You're signed in",
                &format!(
                    "OpenRemote Cloud is on for {}. You can close this tab.",
                    escape(&signed_in.account.email)
                ),
            )
        }
        Err(e) => page(
            StatusCode::BAD_REQUEST,
            "Sign-in didn't finish",
            &format!(
                "{}. Go back to OpenRemote and try again.",
                escape(&e.to_string())
            ),
        ),
    }
}

fn after_sign_in(app: &Arc<App>, signed_in: &SignedIn) -> bool {
    if signed_in.previous_account.is_some() {
        MachineMcp::left_account(app);
    }
    MachineMcp::signed_in(app);
    {
        let mut store = crate::supervisor::lock_recovering(&app.store);
        if let Err(e) = store.purge_synced() {
            eprintln!(
                "openremote-daemon: signed in, but earlier synced chats could not be removed: {e}"
            );
            return false;
        }
        let _ = store.set_this_device(Some(signed_in.device_id));
    }
    app.start_cloud();
    // Consoles ask again now. A computer that was online stays online, so
    // nothing else would tell them that the sign-in is back.
    app.supervisor.bump_workspace_rev();
    true
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn cloud_error(e: CloudError) -> Response {
    match e {
        CloudError::Registry(e) => registry_error(e),
        CloudError::SignedOut | CloudError::OAuth(OAuthError::Refused(_)) => json_error(
            StatusCode::UNAUTHORIZED,
            "sign in to RMA Cloud again to change your devices",
        ),
        // No answer, or one that says nothing about the sign-in, which may
        // still be good.
        CloudError::OAuth(OAuthError::Http(_) | OAuthError::Failed(_)) => json_error(
            StatusCode::BAD_GATEWAY,
            "moreweb could not be reached to check your sign-in; try again in a moment",
        ),
        other => json_error(StatusCode::INTERNAL_SERVER_ERROR, &other.to_string()),
    }
}

fn registry_error(e: RegistryError) -> Response {
    match e {
        RegistryError::Unauthorized => json_error(StatusCode::UNAUTHORIZED, &e.to_string()),
        RegistryError::Revoked => json_error(StatusCode::GONE, &e.to_string()),
        RegistryError::Refused {
            status, message, ..
        } => json_error(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            &message,
        ),
        RegistryError::Http(e) => json_error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

/// The closed set of Teams routes the signed-in account's bearer may reach:
/// the directory, proof of the account's email, and one team's settings,
/// people, invites, join link, App guidance and shared chats. What is said in
/// a shared chat is read through `/cloud/shared-chats/ask`.
fn team_route_allowed(method: &Method, path: &str) -> bool {
    let parts: Vec<_> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let id = |value: &str| uuid::Uuid::parse_str(value).is_ok() && value.len() == 36;
    let app = |value: &str| {
        !value.is_empty()
            && value.len() <= 40
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    };
    match (method, parts.as_slice()) {
        (&Method::GET | &Method::POST, [""]) => path.is_empty(),
        (&Method::GET | &Method::PATCH | &Method::DELETE, [team]) => id(team),
        (&Method::POST, ["invites", "accept"] | ["email"] | ["email", "confirm"]) => true,
        (&Method::POST, [team, "invites"]) => id(team),
        (&Method::POST, [team, "invites", target, "resend"]) => id(team) && id(target),
        (&Method::PUT | &Method::DELETE, [team, "link"]) => id(team),
        (&Method::PATCH, [team, "members"]) => id(team),
        (&Method::GET, [team, "shares"]) => id(team),
        (&Method::DELETE, [team, "invites" | "members" | "shares", target]) => {
            id(team) && id(target)
        }
        (&Method::PATCH, [team, "members", target]) => id(team) && id(target),
        (&Method::PUT | &Method::DELETE, [team, "apps", slug]) => id(team) && app(slug),
        _ => false,
    }
}

/// Why there is no account to use Teams with.
pub(crate) fn teams_sign_in(err: CloudError) -> Response {
    match err {
        CloudError::SignedOut | CloudError::OAuth(OAuthError::Refused(_)) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "Sign in to RMA Cloud to use Teams.", "code": "signed_out"})),
        )
            .into_response(),
        err => cloud_error(err),
    }
}

/// Account operations never go through the personal device relay. Only this
/// closed set of routes may use the signed-in account's bearer.
pub async fn teams(
    State(app): State<Arc<App>>,
    method: Method,
    uri: Uri,
    body: axum::body::Bytes,
) -> Response {
    let path = uri.path().strip_prefix("/cloud/teams").unwrap_or("/");
    if !team_route_allowed(&method, path) {
        return json_error(StatusCode::NOT_FOUND, "Unknown Teams action.");
    }
    // A bulk invite of 200 addresses fits with room to spare.
    if body.len() > 64 * 1024 {
        return json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The team request is too large.",
        );
    }
    let payload = if matches!(method, Method::POST | Method::PATCH | Method::PUT) {
        match serde_json::from_slice::<Value>(&body) {
            Ok(data) => Some(data),
            Err(_) => {
                return json_error(
                    StatusCode::BAD_REQUEST,
                    "The team request could not be read.",
                );
            }
        }
    } else {
        None
    };
    let token = match app.cloud.account_token().await {
        Ok(token) => token,
        Err(err) => return teams_sign_in(err),
    };
    match app
        .cloud
        .registry()
        .teams(method.as_str(), path, &token, payload.as_ref())
        .await
    {
        Ok(Value::Null) if method == Method::DELETE => StatusCode::NO_CONTENT.into_response(),
        Ok(data) => Json(data).into_response(),
        // The Cloud's own code rides along, so the console can tell a refusal
        // from a route this Cloud server does not have yet.
        Err(RegistryError::Refused {
            status,
            code,
            message,
        }) => (
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            Json(json!({"error": message, "code": code})),
        )
            .into_response(),
        Err(err) => registry_error(err),
    }
}

/// The account's devices with who is online, from this device's view.
pub async fn devices(State(app): State<Arc<App>>) -> Response {
    let Some(mesh) = app.cloud.mesh() else {
        return Json(json!({"devices": [], "auto_update": true})).into_response();
    };
    let me = mesh.me();
    let devices: Vec<Value> = mesh
        .peers()
        .into_iter()
        .map(|peer| {
            let mut value = serde_json::to_value(&peer).unwrap_or(Value::Null);
            value["this_device"] = json!(peer.id == me);
            value
        })
        .collect();
    Json(json!({"devices": devices, "auto_update": mesh.auto_update()})).into_response()
}

#[derive(Deserialize)]
pub struct KindBody {
    kind: String,
}

/// Makes a desktop a machine (or back): this one or another of the user's.
pub async fn set_kind(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Json(body): Json<KindBody>,
) -> Response {
    if !matches!(body.kind.as_str(), "desktop" | "machine") {
        return json_error(StatusCode::BAD_REQUEST, "kind is desktop or machine");
    }
    if body.kind == "machine" && is_phone_device(&app, &id) {
        return json_error(StatusCode::CONFLICT, "a phone can't be a machine");
    }
    let token = match app.cloud.account_token().await {
        Ok(token) => token,
        Err(e) => return cloud_error(e),
    };
    match app
        .cloud
        .registry()
        .patch(&token, &id, &json!({"kind": body.kind}))
        .await
    {
        Ok(device) => {
            if let Some(mesh) = app.cloud.mesh() {
                mesh.refresh_now();
            }
            Json(device).into_response()
        }
        Err(e) => registry_error(e),
    }
}

/// Whether device `id` is a phone: this one by its own config, another by
/// the platform it registered with.
fn is_phone_device(app: &App, id: &str) -> bool {
    use openremote_cloud::config::is_phone;
    if app.cloud.device_id().is_some_and(|me| me.to_string() == id) {
        return is_phone(&app.cloud.config().platform);
    }
    app.cloud.mesh().is_some_and(|mesh| {
        mesh.peers()
            .iter()
            .any(|peer| peer.id.to_string() == id && is_phone(&peer.platform))
    })
}

/// Removes a device from the account. Removing this one leaves Cloud here:
/// its synced chats go, its private chats stay.
pub async fn remove_device(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    if app.cloud.device_id().is_some_and(|me| me.to_string() == id) {
        if let Err(e) = app.cloud.leave().await {
            return cloud_error(e);
        }
        MachineMcp::left_account(&app);
        // Leaving Cloud means this device stops keeping the account's chats.
        // The console reports this call's answer as the sign-out, so a purge
        // that failed must not come back as one: it says so instead.
        let purged = {
            let mut store = crate::supervisor::lock_recovering(&app.store);
            store.purge_synced()
        };
        if let Err(e) = purged {
            eprintln!(
                "openremote-daemon: left Cloud, but the synced chats could not be removed: {e}"
            );
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "this computer left Cloud, but its copies of the account's chats could not be removed; try again",
            );
        }
        return Json(app.cloud.view()).into_response();
    }
    let token = match app.cloud.account_token().await {
        Ok(token) => token,
        Err(e) => return cloud_error(e),
    };
    match app.cloud.registry().delete(&token, &id).await {
        Ok(()) => {
            if let Some(mesh) = app.cloud.mesh() {
                mesh.refresh_now();
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => registry_error(e),
    }
}

/// How long an answer may take: installing a harness runs a real installer,
/// and an App may be slow to start.
fn timeout_for(method: &Method, rest: &str) -> std::time::Duration {
    let secs = if method == Method::POST
        && rest.starts_with("machines/")
        && rest.ends_with("/harnesses")
    {
        900
    } else if method == Method::POST && matches!(rest, "sessions" | "sessions/with-app-account") {
        90
    } else if method == Method::GET && rest.contains("/accounts/") && rest.ends_with("/models") {
        // The App is started on the account to say.
        90
    } else if method == Method::POST && rest.ends_with("/title/generate") {
        // The App may have to start, and then its model writes.
        90
    } else {
        30
    };
    std::time::Duration::from_secs(secs)
}

/// The chat a fork on another device made, from that device's answer.
fn forked_chat(method: &Method, rest: &str, body: &[u8]) -> Option<openremote_core::SessionId> {
    let of = rest.strip_prefix("sessions/")?.strip_suffix("/fork")?;
    if method != Method::POST || of.contains('/') {
        return None;
    }
    let answer: Value = serde_json::from_slice(body).ok()?;
    openremote_core::SessionId::parse(answer["session"]["id"].as_str()?)
}

/// The console's request to another device, carried over the mesh and
/// answered by that device's own API (through its gate).
pub async fn passthrough(
    State(app): State<Arc<App>>,
    Path((id, rest)): Path<(String, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let Some(mesh) = app.cloud.mesh() else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "not connected to OpenRemote Cloud",
        );
    };
    let Some(device) = DeviceId::parse(&id) else {
        return json_error(StatusCode::NOT_FOUND, "no such device");
    };
    let path = match uri.query() {
        Some(q) => format!("/{rest}?{q}"),
        None => format!("/{rest}"),
    };
    let request = openremote_cloud::rpc::Request {
        method: method.to_string(),
        path,
        content_type: headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        body: body.to_vec(),
    };
    match mesh
        .request(device, request, timeout_for(&method, &rest))
        .await
    {
        Ok(response) => {
            // A fork is a new chat there. Copied here before the answer, as a
            // new chat is, so it opens, streams and takes changes at once.
            if response.status == 201 {
                if let Some(id) = forked_chat(&method, &rest, &response.body) {
                    crate::sync::pull(&app, device, id, device).await;
                }
            }
            let status = StatusCode::from_u16(response.status).unwrap_or(StatusCode::BAD_GATEWAY);
            let content_type = response
                .content_type
                .unwrap_or_else(|| "application/octet-stream".into());
            (
                status,
                [(header::CONTENT_TYPE, content_type)],
                response.body,
            )
                .into_response()
        }
        Err(e @ (MeshError::Offline(_) | MeshError::CutOff)) => {
            json_error(StatusCode::SERVICE_UNAVAILABLE, &e.to_string())
        }
        Err(e @ (MeshError::Unknown | MeshError::KeyChanged(_))) => {
            // Told apart from a route the machine's RMA does not have yet.
            let code = match e {
                MeshError::Unknown => "not-yours",
                _ => "key-changed",
            };
            let body = json!({"error": e.to_string(), "code": code});
            (StatusCode::NOT_FOUND, Json(body)).into_response()
        }
        Err(e) => json_error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

/// Fails fast, without a round trip, when a device can't take the request:
/// the status and message to answer with.
fn check_device(
    mesh: &openremote_cloud::Mesh,
    device: DeviceId,
) -> Result<(), (StatusCode, String)> {
    match mesh.peer(device) {
        None => Err((
            StatusCode::NOT_FOUND,
            "that device isn't one of yours".into(),
        )),
        Some(p) if !p.online && mesh.is_cut_off() => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            MeshError::CutOff.to_string(),
        )),
        Some(p) if !p.online => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            format!("{} is offline", p.name),
        )),
        Some(p) if p.kind != "machine" => {
            Err((StatusCode::CONFLICT, format!("{} isn't a machine", p.name)))
        }
        Some(_) => Ok(()),
    }
}

fn mesh_response(result: Result<openremote_cloud::rpc::Response, MeshError>) -> Response {
    match result {
        Ok(response) => {
            let status = StatusCode::from_u16(response.status).unwrap_or(StatusCode::BAD_GATEWAY);
            let content_type = response
                .content_type
                .unwrap_or_else(|| "application/octet-stream".into());
            (
                status,
                [(header::CONTENT_TYPE, content_type)],
                response.body,
            )
                .into_response()
        }
        Err(e @ (MeshError::Offline(_) | MeshError::CutOff)) => {
            json_error(StatusCode::SERVICE_UNAVAILABLE, &e.to_string())
        }
        Err(e) => json_error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

/// What a machine whose RMA does not know of App accounts yet comes to.
const UPDATE_FOR_ACCOUNTS: &str = "Update RMA on that machine to use an App account.";
const UPDATE_FOR_TITLES: &str = "Update RMA on that machine to regenerate titles.";

/// Whether the machine answered that it has no such route. One that has it
/// says in JSON what else is wrong, and that is for the person to read.
fn lacks_route(response: &openremote_cloud::rpc::Response) -> bool {
    match serde_json::from_slice::<Value>(&response.body) {
        Err(_) => matches!(response.status, 404 | 405),
        // An older one took `/sessions/with-app-account` for a chat's own
        // address, which it does not open to other devices.
        Ok(said) => response.status == 403 && said["error"] == crate::http::NOT_FOR_PEERS,
    }
}

/// A new chat on another of the user's devices: created there (it runs
/// there), then copied here so it opens at once.
pub async fn create_remote(
    app: &Arc<App>,
    device: DeviceId,
    _request_id: &str,
    body: &Value,
) -> Response {
    let Some(mesh) = app.cloud.mesh() else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "not connected to OpenRemote Cloud",
        );
    };
    if let Err((status, message)) = check_device(&mesh, device) {
        return json_error(status, &message);
    }
    let managed = body["app_account_id"].is_string();
    let request = openremote_cloud::rpc::Request {
        method: "POST".into(),
        path: if managed {
            "/sessions/with-app-account".into()
        } else {
            "/sessions".into()
        },
        content_type: Some("application/json".into()),
        body: body.to_string().into_bytes(),
    };
    let result = mesh
        .request(device, request, std::time::Duration::from_secs(90))
        .await;
    if let Ok(response) = &result {
        if managed && lacks_route(response) {
            return json_error(StatusCode::CONFLICT, UPDATE_FOR_ACCOUNTS);
        }
        if response.status == 201 {
            let created: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
            if let Some(id) = created["id"]
                .as_str()
                .and_then(openremote_core::SessionId::parse)
            {
                crate::sync::pull(app, device, id, device).await;
            }
        }
    }
    mesh_response(result)
}

/// Delete a chat on the computer it runs on. The answer to give when that
/// computer refused; `None` when the chat is gone there, or when the computer
/// is away or too old to be asked and learns of the delete the next time it
/// syncs.
pub async fn delete_there(
    app: &Arc<App>,
    runner: DeviceId,
    id: openremote_core::SessionId,
) -> Option<Response> {
    let mesh = app.cloud.mesh()?;
    check_device(&mesh, runner).ok()?;
    let request = openremote_cloud::rpc::Request {
        method: "DELETE".into(),
        path: format!("/sessions/{id}"),
        content_type: None,
        body: Vec::new(),
    };
    let result = mesh
        .request(runner, request, std::time::Duration::from_secs(40))
        .await;
    match &result {
        Ok(answer) if answer.status < 400 || answer.status == 404 => None,
        Ok(answer) if lacks_route(answer) => None,
        _ => Some(mesh_response(result)),
    }
}

const FORWARDED: &[&str] = &[
    "/sessions/{id}/prompts",
    "/sessions/{id}/queue",
    "/sessions/{id}/queue/resume",
    "/sessions/{id}/queue/{item}/remove",
    "/sessions/{id}/queue/{item}/steer",
    "/sessions/{id}/steer",
    "/sessions/{id}/settings",
    "/sessions/{id}/interrupt",
    "/sessions/{id}/stop",
    "/sessions/{id}/resume",
    "/sessions/{id}/wake",
    "/sessions/{id}/title",
    "/sessions/{id}/title/generate",
    "/sessions/{id}/workspace",
    "/sessions/{id}/app",
    "/sessions/{id}/next-app",
    "/sessions/{id}/app/with-app-account",
    "/sessions/{id}/next-app/with-app-account",
    "/sessions/{id}/tasks/{task}/stop",
    "/decisions/{id}/answer",
];

/// Reads that only the device running the chat can answer.
const FORWARDED_READS: &[&str] = &["/sessions/{id}/tasks"];

/// Actions on a copy of a chat that runs on another device go to that
/// device, so the console never has to know where a chat runs.
pub async fn forward_remote(
    State(app): State<Arc<App>>,
    matched: Option<axum::extract::MatchedPath>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = matched.as_ref().map(|m| m.as_str()).unwrap_or_default();
    let forwards = match *request.method() {
        Method::POST => FORWARDED.contains(&path),
        Method::GET => FORWARDED_READS.contains(&path),
        _ => false,
    };
    if !forwards {
        return next.run(request).await;
    }
    let id = request
        .uri()
        .path()
        .split('/')
        .nth(2)
        .unwrap_or_default()
        .to_string();
    let executor = {
        let store = crate::supervisor::lock_recovering(&app.store);
        let session = if path.starts_with("/decisions/") {
            openremote_core::DecisionId::parse(&id)
                .and_then(|d| store.decision(&d).ok().map(|d| d.session_id))
                .and_then(|s| store.session(&s).ok())
        } else {
            openremote_core::SessionId::parse(&id).and_then(|s| store.session(&s).ok())
        };
        session
            .filter(|s| !store.executes_here(s))
            .and_then(|s| s.executor)
    };
    let Some(executor) = executor else {
        return next.run(request).await;
    };
    let Some(mesh) = app.cloud.mesh() else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "this chat runs on another device - sign in to OpenRemote Cloud to reach it",
        );
    };
    if let Err((status, message)) = check_device(&mesh, executor) {
        return json_error(status, &message);
    }
    let (parts, body) = request.into_parts();
    let Ok(body) = axum::body::to_bytes(body, openremote_cloud::rpc::MAX_REQUEST).await else {
        return json_error(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large");
    };
    let on_account = path.ends_with("/with-app-account");
    let new_title = path.ends_with("/title/generate");
    let wait = timeout_for(&parts.method, path);
    let names_account = matches!(path, "/sessions/{id}/app" | "/sessions/{id}/next-app")
        && serde_json::from_slice::<Value>(&body).is_ok_and(|body| {
            body["app_account_id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty())
        });
    let forwarded = openremote_cloud::rpc::Request {
        method: parts.method.to_string(),
        path: if names_account {
            format!("{}/with-app-account", parts.uri.path())
        } else {
            parts
                .uri
                .path_and_query()
                .map(|p| p.as_str().to_string())
                .unwrap_or_default()
        },
        content_type: parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string),
        body: body.to_vec(),
    };
    let result = mesh.request(executor, forwarded, wait).await;
    if new_title && result.as_ref().is_ok_and(lacks_route) {
        return json_error(StatusCode::CONFLICT, UPDATE_FOR_TITLES);
    }
    if (on_account || names_account) && result.as_ref().is_ok_and(lacks_route) {
        return json_error(StatusCode::CONFLICT, UPDATE_FOR_ACCOUNTS);
    }
    mesh_response(result)
}

/// A one-time install command that adds a machine (Linux for now) to the
/// account. Pointed at a non-default backend, the command carries that
/// backend along so the new machine joins the same one.
pub async fn create_enrollment(State(app): State<Arc<App>>) -> Response {
    let token = match app.cloud.account_token().await {
        Ok(token) => token,
        Err(e) => return cloud_error(e),
    };
    let me = app.cloud.device_id().map(|d| d.to_string());
    let body = json!({"platform": "linux", "created_by_device": me});
    let mut created = match app.cloud.registry().create_enrollment(&token, &body).await {
        Ok(created) => created,
        Err(e) => return registry_error(e),
    };
    let config = app.cloud.config();
    if config.api_base != openremote_cloud::config::DEFAULT_API {
        if let Some(command) = created["install_command"].as_str() {
            let pointed = command.replacen(
                "| sh",
                &format!(
                    "| OPENREMOTE_CLOUD_API={} OPENREMOTE_AUTH_ISSUER={} sh",
                    config.api_base, config.auth_issuer
                ),
                1,
            );
            created["install_command"] = json!(pointed);
        }
    }
    (StatusCode::CREATED, Json(created)).into_response()
}

#[cfg(test)]
mod tests {
    use super::{cloud_error, forked_chat, lacks_route, page, team_route_allowed, timeout_for};
    use axum::http::{Method, StatusCode};
    use openremote_cloud::CloudError;
    use openremote_cloud::oauth::OAuthError;
    use openremote_cloud::rpc::Response;
    use serde_json::json;

    #[test]
    fn an_app_has_time_to_start_before_it_lists_an_accounts_models() {
        let secs = |rest| timeout_for(&Method::GET, rest).as_secs();
        assert_eq!(secs("harnesses/pi/accounts/a/models"), 90);
        assert_eq!(secs("harnesses/pi/models"), 30);
        assert_eq!(secs("harnesses/pi/accounts"), 30);
        let post = |rest| timeout_for(&Method::POST, rest).as_secs();
        assert_eq!(post("sessions/a/title/generate"), 90);
        assert_eq!(post("sessions/a/title"), 30);
    }

    #[test]
    fn only_a_machine_without_the_route_is_told_to_update() {
        let bare = |status| Response {
            status,
            content_type: None,
            body: Vec::new(),
        };
        let said = |status, error: &str| Response::json(status, &json!({ "error": error }));
        for older in [
            bare(404),
            bare(405),
            said(403, "not available to your other devices"),
        ] {
            assert!(lacks_route(&older), "{older:?}");
        }
        for answer in [
            bare(200),
            bare(500),
            said(403, "this computer has not consented to remote control"),
            said(404, "no such chat"),
            said(409, "That App account is not on this machine."),
        ] {
            assert!(!lacks_route(&answer), "{answer:?}");
        }
    }

    #[test]
    fn a_fork_made_on_another_device_is_known_from_its_answer() {
        let id = openremote_core::SessionId::new();
        let answer = json!({ "session": { "id": id } }).to_string();
        let found =
            |method: Method, rest: &str, body: &str| forked_chat(&method, rest, body.as_bytes());
        assert_eq!(
            found(Method::POST, "sessions/a-chat/fork", &answer),
            Some(id)
        );
        assert_eq!(found(Method::GET, "sessions/a-chat/fork", &answer), None);
        assert_eq!(
            found(Method::POST, "sessions/a-chat/prompts", &answer),
            None
        );
        assert_eq!(found(Method::POST, "sessions/a/b/fork", &answer), None);
        assert_eq!(found(Method::POST, "sessions/a-chat/fork", "{}"), None);
        assert_eq!(found(Method::POST, "sessions/a-chat/fork", "no"), None);
    }

    #[test]
    fn teams_reach_only_their_closed_set_of_routes() {
        let team = "/8c533a58-03c9-4025-a823-0cf59702942a";
        let person = "9d533a58-03c9-4025-a823-0cf59702942b";
        let allowed = [
            (Method::GET, String::new()),
            (Method::POST, String::new()),
            (Method::POST, "/invites/accept".into()),
            (Method::POST, "/email".into()),
            (Method::POST, "/email/confirm".into()),
            (Method::GET, team.into()),
            (Method::PATCH, team.into()),
            (Method::DELETE, team.into()),
            (Method::POST, format!("{team}/invites")),
            (Method::PATCH, format!("{team}/members")),
            (Method::DELETE, format!("{team}/invites/{person}")),
            (Method::POST, format!("{team}/invites/{person}/resend")),
            (Method::PUT, format!("{team}/link")),
            (Method::DELETE, format!("{team}/link")),
            (Method::DELETE, format!("{team}/members/{person}")),
            (Method::PATCH, format!("{team}/members/{person}")),
            (Method::GET, format!("{team}/shares")),
            (Method::DELETE, format!("{team}/shares/{person}")),
            (Method::PUT, format!("{team}/apps/claude")),
            (Method::DELETE, format!("{team}/apps/my-plugin_2")),
        ];
        for (method, path) in allowed {
            assert!(team_route_allowed(&method, &path), "{method} {path}");
        }
        let refused = [
            (Method::GET, "/".to_owned()),
            (Method::PUT, team.into()),
            (Method::GET, "/not-a-team".into()),
            (Method::PATCH, format!("{team}/invites/{person}")),
            (Method::PUT, format!("{team}/apps/Claude")),
            (Method::PUT, format!("{team}/apps/{}", "x".repeat(41))),
            (Method::GET, format!("{team}/apps/claude")),
            (Method::POST, format!("{team}/members/{person}")),
            (Method::DELETE, format!("{team}/members")),
            (Method::GET, format!("{team}/activity")),
            (Method::POST, format!("{team}/shares/{person}/read")),
            (Method::POST, format!("{team}/shares/{person}/act")),
            (Method::PUT, format!("{team}/shares/{person}")),
            (Method::GET, "/email".into()),
            (Method::POST, "/email/other".into()),
            (Method::GET, format!("{team}/link")),
            (Method::POST, format!("{team}/invites/{person}")),
            (Method::POST, format!("{team}/invites/not-an-invite/resend")),
        ];
        for (method, path) in refused {
            assert!(!team_route_allowed(&method, &path), "{method} {path}");
        }
    }

    /// Only an ended sign-in asks for a new one. An account service that is
    /// down for a moment says nothing about it.
    #[test]
    fn only_an_ended_sign_in_asks_for_a_new_one() {
        let status = |e: CloudError| cloud_error(e).status();
        assert_eq!(status(CloudError::SignedOut), StatusCode::UNAUTHORIZED);
        assert_eq!(
            status(CloudError::OAuth(OAuthError::Refused("spent".into()))),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(CloudError::OAuth(OAuthError::Failed("down".into()))),
            StatusCode::BAD_GATEWAY
        );
    }

    /// The page that ends a sign-in is the studio's last word in the flow, so
    /// it carries the same contact links as the sign-in screens themselves.
    #[tokio::test]
    async fn the_sign_in_page_carries_the_contact_links() {
        let response = page(StatusCode::OK, "Sign-in cancelled", "Nothing changed.");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("the page body");
        let html = String::from_utf8(body.to_vec()).expect("utf-8 html");
        for link in [
            "https://github.com/morewebs",
            "https://t.me/iWebbIO",
            "mailto:info@moreweb.space",
        ] {
            assert!(html.contains(link), "{link} is on the sign-in page");
        }
        assert!(html.contains("Contact us"), "the mail link has a label");
    }
}
