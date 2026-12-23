//! This computer's hosted link: made, paused, replaced and read at the
//! gateway with the account's own sign-in.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use openremote_cloud::CloudError;
use openremote_cloud::oauth::OAuthError;
use openremote_cloud::registry::RegistryError;
use serde::Serialize;
use serde_json::{Value, json};

use super::settings::Endpoint;
use super::{MachineMcp, Refusal, off, peer};
use crate::app::App;

/// How long the page waits for the gateway before it shows what it has.
const LOOK_TIME: Duration = Duration::from_secs(3);
/// How long an answer of the gateway's is good for.
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// How many apps are remembered as already listed.
const MET_MOST: usize = 1_000;
/// How long pausing the link may take, after the switch is already off.
const PAUSE_TIME: Duration = Duration::from_secs(20);

/// What the gateway last said about the link, for the page.
#[derive(Clone, Default)]
pub(super) struct Hosted {
    looked: Option<Instant>,
    /// The account and link it is about.
    about: (Option<String>, Option<String>),
    pub privacy_mode: Option<String>,
    /// `on`, `paused` or `gone`, when known.
    pub state: Option<&'static str>,
    pub agents: Vec<Value>,
    pub agents_error: Option<Problem>,
}

/// Why the gateway's side of the page is missing or old. The page picks its
/// advice by the code: waiting does not help somebody who has to sign in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Problem {
    code: String,
    message: String,
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        Self {
            code: refusal.code,
            message: refusal.message,
        }
    }
}

fn unreachable() -> Refusal {
    Refusal::new(
        StatusCode::BAD_GATEWAY,
        "cloud_unreachable",
        "Could not reach RMA Cloud. Check the connection and try again.",
    )
}

fn too_old() -> Refusal {
    Refusal::new(
        StatusCode::BAD_GATEWAY,
        "gateway_too_old",
        "RMA Cloud does not support Machine MCP yet. Try again later.",
    )
}

fn turned_off() -> Refusal {
    Refusal::new(
        StatusCode::CONFLICT,
        "turned_off",
        "Machine MCP was turned off while the link was being made.",
    )
}

fn not_saved(e: &std::io::Error) -> Refusal {
    Refusal::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "not_saved",
        format!("Could not save the Machine MCP settings: {e}"),
    )
}

fn refused(app: &App, e: CloudError) -> Refusal {
    let sign_in = || {
        Refusal::new(
            StatusCode::UNAUTHORIZED,
            "signed_out",
            "Sign in to RMA Cloud on this computer first.",
        )
    };
    match e {
        CloudError::SignedOut if app.cloud.enrolled() && !app.cloud.can_manage_account() => {
            Refusal::new(
                StatusCode::CONFLICT,
                "account_sign_in_required",
                "This computer joined with a code and holds no account sign-in, so its link \
                 cannot be managed from here.",
            )
        }
        CloudError::SignedOut
        | CloudError::OAuth(OAuthError::Refused(_))
        | CloudError::Registry(RegistryError::Unauthorized) => sign_in(),
        CloudError::OAuth(OAuthError::Http(_) | OAuthError::Failed(_))
        | CloudError::Registry(RegistryError::Http(_)) => unreachable(),
        // A refusal with no code of its own is not this gateway's: the
        // request was not understood at all.
        CloudError::Registry(RegistryError::Refused { status, code, .. })
            if matches!(status, 404 | 405 | 422) && code == "refused" =>
        {
            too_old()
        }
        CloudError::Registry(RegistryError::Refused {
            status,
            code,
            message,
        }) => Refusal {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
            code,
            message,
        },
        CloudError::Registry(e @ RegistryError::Revoked) => {
            Refusal::new(StatusCode::GONE, "device_revoked", e.to_string())
        }
        other => Refusal::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "cloud_failed",
            other.to_string(),
        ),
    }
}

/// The public address of a path the gateway named: its own origin, whatever
/// path its API is under.
fn public_url(api_base: &str, path: &str) -> Option<String> {
    let base: axum::http::Uri = api_base.parse().ok()?;
    let (scheme, host) = (base.scheme_str()?, base.authority()?);
    path.starts_with('/')
        .then(|| format!("{scheme}://{host}{path}"))
}

/// Gone already is as good as deleted.
fn deleted(result: Result<(), RegistryError>) -> Result<(), RegistryError> {
    match result {
        Err(RegistryError::Refused { status: 404, .. }) => Ok(()),
        other => other,
    }
}

/// Makes this computer's link, or gets the one it has back, switched on.
/// Safe to repeat after any part of it failed.
async fn provision(app: &Arc<App>, allow_cloud_features: bool) -> Result<Endpoint, Refusal> {
    let cloud = &app.cloud;
    let registry = cloud.registry();
    let token = cloud.account_token().await.map_err(|e| refused(app, e))?;
    let fail = |e: RegistryError| refused(app, CloudError::Registry(e));
    let (Some(device), Some(account)) = (cloud.device_id(), cloud.account_id()) else {
        return Err(refused(app, CloudError::SignedOut));
    };
    for id in app.machine_mcp.settings().retired {
        deleted(registry.delete_mcp_endpoint(&token, &id).await).map_err(fail)?;
        app.machine_mcp
            .switch()
            .settings
            .retired
            .retain(|r| *r != id);
    }
    let wanted = json!({
        "kind": "machine",
        "device_id": device.to_string(),
        "name": peer::link_name(app),
    });
    let needs_cloud_features = |e: &RegistryError| matches!(e, RegistryError::Refused { code, .. } if code == "cloud_features_required");
    // Asked for before the account's mode is touched: a gateway that cannot
    // make the link must not cost the user end-to-end only for nothing.
    let mut made = registry.create_mcp_endpoint(&token, &wanted).await;
    if made.as_ref().is_err_and(needs_cloud_features) {
        if !allow_cloud_features {
            return Err(Refusal::new(
                StatusCode::CONFLICT,
                "cloud_features_required",
                "This account is end-to-end encrypted only. Machine MCP needs Cloud features.",
            ));
        }
        registry
            .set_prefs(&token, &json!({"privacy_mode": "cloud_features"}))
            .await
            .map_err(fail)?;
        made = registry.create_mcp_endpoint(&token, &wanted).await;
    }
    let row = match made {
        Ok(body) => body["endpoint"].clone(),
        Err(e) => return Err(fail(e)),
    };
    let id = row["id"].as_str().unwrap_or_default().to_string();
    if row["kind"] != "machine" {
        // It made an ordinary link instead. That one reaches chats, which
        // nobody asked for, so it goes; if it cannot go now, it goes before
        // the next attempt.
        if !id.is_empty() && deleted(registry.delete_mcp_endpoint(&token, &id).await).is_err() {
            let mut switch = app.machine_mcp.switch();
            switch.settings.retired.push(id);
            let _ = switch.settings.save(&app.machine_mcp.ctx);
        }
        return Err(too_old());
    }
    let path = row["path"].as_str().unwrap_or_default().to_string();
    match public_url(&cloud.config().api_base, &path) {
        Some(url) if !id.is_empty() => Ok(Endpoint {
            id,
            path,
            url,
            account,
        }),
        _ => Err(Refusal::new(
            StatusCode::BAD_GATEWAY,
            "bad_answer",
            "RMA Cloud answered without a link. Try again later.",
        )),
    }
}

impl MachineMcp {
    /// Records the link and switches on, unless it was turned off since
    /// `turned_off` was read. The link is kept either way, so whoever turned
    /// it off can pause it.
    fn switch_on(&self, endpoint: Endpoint, turned_off_at: u64) -> Result<(), Refusal> {
        let mut switch = self.switch();
        switch.settings.endpoint = Some(endpoint);
        // A new link has a list of its own.
        self.met().clear();
        let still_wanted = switch.turned_off == turned_off_at;
        switch.settings.enabled = still_wanted;
        if let Err(e) = switch.settings.save(&self.ctx) {
            switch.settings.enabled = false;
            return Err(not_saved(&e));
        }
        if still_wanted {
            Ok(())
        } else {
            Err(turned_off())
        }
    }

    pub(super) async fn turn_on(app: &Arc<App>, allow_cloud_features: bool) -> Result<(), Refusal> {
        let feature = &app.machine_mcp;
        let asked_at = feature.switch().turned_off;
        let _changing = feature.changing.lock().await;
        if feature.switch().turned_off != asked_at {
            return Err(turned_off());
        }
        let result = match provision(app, allow_cloud_features).await {
            Ok(endpoint) => feature.switch_on(endpoint, asked_at),
            Err(e) => Err(e),
        };
        feature.look_again().await;
        feature.changed();
        result
    }

    /// Off first, here, whatever happens next: then the work stops, then the
    /// gateway hears of it when it can.
    pub(super) async fn turn_off(app: &Arc<App>) -> Result<(), Refusal> {
        let feature = &app.machine_mcp;
        let saved = {
            let mut switch = feature.switch();
            switch.turned_off += 1;
            switch.settings.enabled = false;
            switch.settings.save(&feature.ctx)
        };
        feature.changed();
        feature.stop_work().await;
        let shared = Arc::clone(app);
        tokio::spawn(async move {
            let _ = tokio::time::timeout(PAUSE_TIME, pause(&shared)).await;
        });
        feature.changed();
        saved.map_err(|e| not_saved(&e))
    }

    /// Gives the link up for a new one. The old one is refused here at once,
    /// before the gateway is asked to delete it.
    pub(super) async fn new_link(app: &Arc<App>) -> Result<(), Refusal> {
        let feature = &app.machine_mcp;
        let asked_at = feature.switch().turned_off;
        let _changing = feature.changing.lock().await;
        if feature.live(app).is_none() {
            return Err(off());
        }
        // Without a sign-in to replace it with, the old link stays.
        app.cloud
            .account_token()
            .await
            .map_err(|e| refused(app, e))?;
        {
            let mut switch = feature.switch();
            if let Some(old) = switch.settings.endpoint.take() {
                switch.settings.retired.push(old.id);
            }
            switch.settings.enabled = false;
            switch
                .settings
                .save(&feature.ctx)
                .map_err(|e| not_saved(&e))?;
        }
        feature.stop_work().await;
        let result = match provision(app, false).await {
            Ok(endpoint) => feature.switch_on(endpoint, asked_at),
            Err(e) => Err(e),
        };
        feature.look_again().await;
        feature.changed();
        result
    }

    /// Ends one app's sign-in, then the commands it started here.
    pub(super) async fn disconnect(app: &Arc<App>, client_id: &str) -> Result<(), Refusal> {
        let feature = &app.machine_mcp;
        let endpoint = feature.settings().endpoint.ok_or_else(off)?;
        let token = app
            .cloud
            .account_token()
            .await
            .map_err(|e| refused(app, e))?;
        app.cloud
            .registry()
            .disconnect_mcp_client(&token, &endpoint.id, client_id)
            .await
            .map_err(|e| refused(app, CloudError::Registry(e)))?;
        let client = peer::client_key(client_id);
        feature.met().remove(&client);
        feature.stop_client(&client).await;
        feature.look_again().await;
        feature.changed();
        Ok(())
    }

    /// Forgets how fresh the gateway's last answer is.
    pub(super) async fn look_again(&self) {
        self.hosted.lock().await.looked = None;
    }

    /// An app is about to work here. The first time, the page asks the
    /// gateway for its list again, which has the app in it by now.
    pub(super) fn meet(app: &Arc<App>, client: &str) {
        {
            let mut met = app.machine_mcp.met();
            if met.contains(client) {
                return;
            }
            // Only a memory of what the page has asked for already.
            if met.len() >= MET_MOST {
                met.clear();
            }
            met.insert(client.to_string());
        }
        // Not the call's to wait for: the list may be on its way right now.
        let app = Arc::clone(app);
        tokio::spawn(async move {
            app.machine_mcp.look_again().await;
            app.machine_mcp.changed();
        });
    }

    /// The gateway's side of the page. Waits for it a moment at most, and
    /// keeps what it said before when it does not answer.
    pub(super) async fn hosted(app: &Arc<App>) -> Hosted {
        let feature = &app.machine_mcp;
        let account = app.cloud.account_id();
        let link = feature
            .settings()
            .endpoint
            .filter(|e| Some(&e.account) == account.as_ref())
            .map(|e| e.id);
        let mut hosted = feature.hosted.lock().await;
        let about = (account, link);
        if hosted.about != about {
            *hosted = Hosted {
                about: about.clone(),
                ..Hosted::default()
            };
        }
        if about.0.is_none() || hosted.looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN) {
            return hosted.clone();
        }
        match tokio::time::timeout(LOOK_TIME, look(app, about.1.as_deref())).await {
            Ok(Ok(seen)) => {
                *hosted = Hosted { about, ..seen };
            }
            Ok(Err(e)) => hosted.agents_error = Some(e.into()),
            Err(_) => hosted.agents_error = Some(unreachable().into()),
        }
        hosted.looked = Some(Instant::now());
        hosted.clone()
    }
}

/// Pauses the link at the gateway, unless it was turned on again meanwhile.
async fn pause(app: &Arc<App>) {
    let feature = &app.machine_mcp;
    let _changing = feature.changing.lock().await;
    let settings = feature.settings();
    let (false, Some(endpoint)) = (settings.enabled, settings.endpoint) else {
        return;
    };
    if let Ok(token) = app.cloud.account_token().await {
        let _ = app
            .cloud
            .registry()
            .patch_mcp_endpoint(&token, &endpoint.id, &json!({"enabled": false}))
            .await;
    }
    feature.look_again().await;
    feature.changed();
}

/// Asks the gateway about the account's mode, the link and its agents.
async fn look(app: &Arc<App>, link: Option<&str>) -> Result<Hosted, Refusal> {
    let registry = app.cloud.registry();
    let fail = |e: RegistryError| refused(app, CloudError::Registry(e));
    if !app.cloud.can_manage_account() {
        let credential = app
            .cloud
            .device_credential()
            .ok_or_else(|| refused(app, CloudError::SignedOut))?;
        let prefs = registry.prefs(&credential).await.map_err(fail)?;
        return Ok(Hosted {
            privacy_mode: prefs["privacy_mode"].as_str().map(str::to_string),
            ..Hosted::default()
        });
    }
    let token = app
        .cloud
        .account_token()
        .await
        .map_err(|e| refused(app, e))?;
    let clients = async {
        match link {
            Some(id) => Some(registry.mcp_clients(&token, id).await),
            None => None,
        }
    };
    let (listed, clients) = tokio::join!(registry.mcp_endpoints(&token), clients);
    let listed = listed.map_err(fail)?;
    let state = link.map(|id| {
        let row = listed["endpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["id"] == id);
        match row.map(|e| e["enabled"].as_bool()) {
            None => "gone",
            Some(Some(false)) => "paused",
            Some(_) => "on",
        }
    });
    let (agents, agents_error) = match clients {
        // A link that is gone has no agents, and `state` says it is gone.
        _ if state == Some("gone") => (Vec::new(), None),
        None => (Vec::new(), None),
        Some(Ok(body)) => {
            let rows = body["clients"].as_array().cloned().unwrap_or_default();
            (rows.iter().map(agent_row).collect(), None)
        }
        Some(Err(e)) => (Vec::new(), Some(fail(e).into())),
    };
    Ok(Hosted {
        privacy_mode: listed["privacy_mode"].as_str().map(str::to_string),
        state,
        agents,
        agents_error,
        ..Hosted::default()
    })
}

/// One agent, with its times in milliseconds like every other on the page.
fn agent_row(row: &Value) -> Value {
    let ms = |key: &str| row[key].as_f64().map(|seconds| (seconds * 1000.0) as i64);
    json!({
        "client_id": row["client_id"],
        "name": row["name"],
        "first_seen_at": ms("first_seen_at"),
        "last_seen_at": ms("last_seen_at"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_lives_at_the_gateways_origin_whatever_path_its_api_has() {
        let path = "/v1/openremote/mcp/mcp_abc";
        for (base, url) in [
            (
                "https://api.moreweb.space/v1/openremote",
                "https://api.moreweb.space/v1/openremote/mcp/mcp_abc",
            ),
            (
                "http://127.0.0.1:4100/dev/v1/openremote/",
                "http://127.0.0.1:4100/v1/openremote/mcp/mcp_abc",
            ),
        ] {
            assert_eq!(public_url(base, path).as_deref(), Some(url));
        }
        assert_eq!(public_url("https://api.moreweb.space", "elsewhere"), None);
        assert_eq!(public_url("not an address", path), None);
    }
}
