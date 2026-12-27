//! A chat stopped by its App's limit, and what is done about it by itself.

use std::collections::BTreeMap;

use super::*;
use crate::limits::{GO_ON, LimitRule, request};

const LONGEST_WAIT: u32 = 3600;
const MOST_RULES: usize = 50;
const MOST_HEADERS: usize = 20;
const LONGEST_TEXT: usize = 20_000;

/// The Apps this chat could go on in, with what is left of each.
pub(super) async fn session_limit(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(id) = SessionId::parse(&id) else {
        return error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let session = match app.supervisor.session(&id) {
        Ok(session) => session,
        Err(err) => return supervisor_error(err),
    };
    let apps = app.supervisor.apps_with_room(&session).await;
    let always = app.limits.saved().switches.remove(&session.harness);
    Json(json!({"limit": session.limit, "apps": apps, "always": always})).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum LimitAction {
    /// Go on now, in `app`.
    Switch,
    /// Go on by itself when the limit resets.
    Later,
    /// Forget what would be done by itself.
    Cancel,
}

#[derive(Deserialize)]
pub(super) struct SessionLimitBody {
    request_id: String,
    action: LimitAction,
    #[serde(default)]
    app: Option<String>,
}

pub(super) async fn post_session_limit(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<SessionLimitBody>,
) -> Response {
    let limits = Arc::clone(&app.limits);
    let sup = Arc::clone(&app.supervisor);
    receipted(
        &app,
        body.request_id,
        &id,
        crate::receipts::MutationKind::Other,
        None,
        |sid| async move {
            // This is what the user wants now, whatever was planned.
            let acted = limits.user_acted(&sid);
            sup.set_limit_next(&sid, None);
            match body.action {
                LimitAction::Switch => {
                    let to = given(body.app)
                        .ok_or_else(|| SupervisorError::Conflict("Name an App.".into()))?;
                    sup.go_on(&sid, GO_ON, Some(&to), acted).await?;
                }
                LimitAction::Later => limits
                    .go_on_at_reset(&sid)
                    .map_err(|why| SupervisorError::Conflict(why.into()))?,
                LimitAction::Cancel => {}
            }
            Ok(serde_json::to_value(sup.session(&sid)?).unwrap_or(Value::Null))
        },
    )
    .await
}

pub(super) async fn limit_rules(State(app): State<Arc<App>>) -> Response {
    Json(app.limits.saved()).into_response()
}

#[derive(Deserialize)]
pub(super) struct SwitchBody {
    request_id: String,
    /// None: do nothing by itself.
    #[serde(default)]
    to: Option<String>,
}

pub(super) async fn put_limit_switch(
    State(app): State<Arc<App>>,
    AxumPath(from): AxumPath<String>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<SwitchBody>,
) -> Response {
    let to = given(body.to);
    let known = app.supervisor.harnesses();
    let limits = Arc::clone(&app.limits);
    receipted_plain(&app, body.request_id, async move {
        if let Some(to) = &to {
            if *to == from || !known.iter().any(|app| app.id == *to) {
                let why = "Choose another App of this computer.";
                return Err((StatusCode::BAD_REQUEST, why.into()));
            }
        }
        limits
            .change(|saved| {
                saved.switches_from_peers.remove(&from);
                if peer.is_some() && to.is_some() {
                    saved.switches_from_peers.insert(from.clone());
                }
                match to {
                    Some(to) => saved.switches.insert(from, to),
                    None => saved.switches.remove(&from),
                }
            })
            .map_err(not_saved)?;
        Ok(json!(limits.saved()))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct HeaderBody {
    name: String,
    /// Left out, the value the rule has is kept.
    #[serde(default)]
    value: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct LimitRuleBody {
    request_id: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    harness: String,
    #[serde(default)]
    workspace: Option<String>,
    method: String,
    url: String,
    #[serde(default)]
    headers: Vec<HeaderBody>,
    #[serde(default)]
    body: Option<String>,
    wait_seconds: u32,
    #[serde(default)]
    text: String,
    #[serde(default)]
    enabled: Option<bool>,
}

fn not_saved(err: std::io::Error) -> PluginFailure {
    let why = format!("RMA could not save this: {err}");
    (StatusCode::INTERNAL_SERVER_ERROR, why)
}

/// The rule the body describes, and its headers' values.
fn rule_from(
    app: &App,
    body: LimitRuleBody,
    from_peer: bool,
) -> Result<(LimitRule, BTreeMap<String, String>), PluginFailure> {
    let refuse = |why: &str| (StatusCode::BAD_REQUEST, why.to_string());
    let saved = match &body.id {
        Some(id) => {
            let rules = app.limits.saved().rules;
            let rule = rules.into_iter().find(|rule| rule.id == *id);
            Some(rule.ok_or((StatusCode::NOT_FOUND, "This automation is gone.".into()))?)
        }
        None => None,
    };
    let url = body.url.trim().to_string();
    let method = body.method.trim().to_ascii_uppercase();
    request::check(&url, &method).map_err(|why| refuse(&why))?;
    if !app
        .supervisor
        .harnesses()
        .iter()
        .any(|known| known.id == body.harness)
    {
        return Err(refuse("Choose an App of this computer."));
    }
    if body.wait_seconds > LONGEST_WAIT {
        return Err(refuse("The wait can be at most one hour."));
    }
    if body.headers.len() > MOST_HEADERS
        || body.text.len() > LONGEST_TEXT
        || body.body.as_ref().is_some_and(|b| b.len() > LONGEST_TEXT)
        || body.name.len() > 200
    {
        return Err(refuse("This is too long."));
    }
    let workspace = given(body.workspace).map(std::path::PathBuf::from);
    if workspace
        .as_ref()
        .is_some_and(|folder| !folder.is_absolute())
    {
        return Err(refuse("Choose a project of this computer."));
    }
    let kept = saved
        .as_ref()
        .map(|rule| app.limits.header_values(&rule.id))
        .unwrap_or_default();
    // A value goes on only to whom it was given for.
    let same_place = saved
        .as_ref()
        .is_some_and(|rule| request::origin_of(&rule.url) == request::origin_of(&url));
    let mut values = BTreeMap::new();
    for header in body.headers {
        let name = header.name.trim().to_string();
        let value = match header.value.filter(|value| !value.is_empty()) {
            Some(value) => value,
            None => match kept.get(&name).filter(|_| same_place) {
                Some(value) => value.clone(),
                None if kept.contains_key(&name) => {
                    let why =
                        format!("The address is another one now. Type the value of {name} again.");
                    return Err(refuse(&why));
                }
                None => String::new(),
            },
        };
        request::check_header(&name, &value).map_err(|why| refuse(&why))?;
        values.insert(name, value);
    }
    let now = openremote_core::now_ms();
    let name = body.name.trim();
    let text = body.text.trim();
    let app_name = app.supervisor.app_name(&body.harness);
    let rule = LimitRule {
        id: saved
            .as_ref()
            .map_or_else(|| uuid::Uuid::new_v4().to_string(), |rule| rule.id.clone()),
        name: if name.is_empty() {
            format!("When {app_name} hits a limit")
        } else {
            name.into()
        },
        harness: body.harness,
        workspace,
        method,
        url,
        headers: values.keys().cloned().collect(),
        body: body.body.filter(|body| !body.trim().is_empty()),
        wait_seconds: body.wait_seconds,
        text: if text.is_empty() { GO_ON } else { text }.into(),
        enabled: body
            .enabled
            .unwrap_or_else(|| saved.as_ref().is_none_or(|rule| rule.enabled)),
        from_peer,
        created_at: saved.as_ref().map_or(now, |rule| rule.created_at),
        runs: saved.map(|rule| rule.runs).unwrap_or_default(),
        updated_at: now,
    };
    Ok((rule, values))
}

pub(super) async fn save_limit_rule(
    State(app): State<Arc<App>>,
    peer: Option<Extension<PeerRequest>>,
    Json(body): Json<LimitRuleBody>,
) -> Response {
    let on = Arc::clone(&app);
    receipted_plain(&app, body.request_id.clone(), async move {
        let (rule, values) = rule_from(&on, body, peer.is_some())?;
        let there = on.limits.saved().rules;
        if there.len() >= MOST_RULES && !there.iter().any(|old| old.id == rule.id) {
            return Err((StatusCode::CONFLICT, "There are too many already.".into()));
        }
        on.limits
            .keep_headers(&rule.id, &values)
            .map_err(|why| (StatusCode::INTERNAL_SERVER_ERROR, why))?;
        let shown = json!(rule);
        on.limits
            .change(
                |saved| match saved.rules.iter_mut().find(|old| old.id == rule.id) {
                    // Runs go on being written while someone edits.
                    Some(old) => {
                        let runs = std::mem::take(&mut old.runs);
                        *old = LimitRule { runs, ..rule };
                    }
                    None => saved.rules.push(rule),
                },
            )
            .map_err(not_saved)?;
        Ok(shown)
    })
    .await
}

/// Sends the request alone, so that a person sees what it answers.
pub(super) async fn test_limit_rule(
    State(app): State<Arc<App>>,
    Json(body): Json<LimitRuleBody>,
) -> Response {
    let on = Arc::clone(&app);
    receipted_plain(&app, body.request_id.clone(), async move {
        let (rule, values) = rule_from(&on, body, false)?;
        Ok(match request::send(&rule, values).await {
            Ok(status) => json!({"ok": (200..300).contains(&status), "status": status}),
            Err(why) => json!({"ok": false, "error": why}),
        })
    })
    .await
}

pub(super) async fn set_limit_rule_enabled(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<EnabledBody>,
) -> Response {
    let limits = Arc::clone(&app.limits);
    receipted_plain(&app, body.request_id, async move {
        let changed = limits
            .change(|saved| {
                let rule = saved.rules.iter_mut().find(|rule| rule.id == id)?;
                rule.enabled = body.enabled;
                Some(json!(rule))
            })
            .map_err(not_saved)?;
        if !body.enabled {
            limits.forget_waits(&id);
        }
        changed.ok_or((StatusCode::NOT_FOUND, "This automation is gone.".into()))
    })
    .await
}

pub(super) async fn remove_limit_rule(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<MachineActionQuery>,
) -> Response {
    let limits = Arc::clone(&app.limits);
    receipted_plain(&app, query.request_id, async move {
        limits
            .change(|saved| saved.rules.retain(|rule| rule.id != id))
            .map_err(not_saved)?;
        limits.forget_waits(&id);
        limits
            .keep_headers(&id, &BTreeMap::new())
            .map_err(|why| (StatusCode::INTERNAL_SERVER_ERROR, why))?;
        Ok(json!({"removed": true}))
    })
    .await
}
