//! ChatGPT plan accounts as connections.
//!
//! The account, its sign-in and its chats stay in `app_accounts`. The store
//! holds only what the user chose about using it: its name, its Apps, and
//! what the last check found. Its id is the account's id.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;

use openremote_core::address::ApiRoot;
use openremote_core::{
    AppState, AppUse, Connection, ConnectionKind, ConnectionModel, ConnectionView,
    EndpointAuthKind, LastCheck, WireFormat,
};
use openremote_gateway::wire::{Format, plan, probe};

use super::check::{Check, Failure, check_after};
use super::{APPS, NOT_YET};
use crate::app::App;
use crate::supervisor::{SupervisorError, lock_recovering};

const PLAN_API: &str = "https://api.openai.com/v1";
const RETRY_MS: i64 = 60 * 1000;
/// How long a plan's model list holds before it is asked for again.
const LISTED_MS: i64 = 60 * 60 * 1000;

/// The Apps a plan works in. Codex signs in with the plan itself. Another App
/// joins this list once its tools were seen to work through the gateway.
const WORKS_IN: [(&str, AppState); 1] = [("codex", AppState::Ready)];

/// Whether an App may run on a plan at all.
pub(super) fn works_in(app: &str) -> bool {
    WORKS_IN.into_iter().any(|(known, _)| known == app)
}

/// Where a plan's requests go.
pub(crate) fn target(
    token: &openremote_core::EndpointSecret,
    path: &str,
) -> Result<openremote_gateway::server::Target, String> {
    let root = ApiRoot::saved(PLAN_API).map_err(|error| error.to_string())?;
    Ok(openremote_gateway::server::Target {
        url: root.url(path),
        headers: vec![("authorization", format!("Bearer {}", token.expose_secret()))],
    })
}

/// When each account's model list was last asked for.
#[derive(Default)]
pub(super) struct Listed(StdMutex<HashMap<String, i64>>);

pub(super) struct Account {
    label: String,
    ready: bool,
}

/// The plan accounts on this machine. None when they cannot be read now,
/// which says nothing about whether they exist.
pub(super) fn accounts(app: &App) -> Option<HashMap<String, Account>> {
    let accounts = app.supervisor.app_accounts("codex").ok()?;
    Some(
        accounts
            .into_iter()
            .filter(|account| account.auth_kind == Some("chatgpt_plan"))
            .map(|account| {
                let ready = account.status == "ready";
                let label = account.label;
                (account.id, Account { label, ready })
            })
            .collect(),
    )
}

/// Gives every signed-in plan account its connection, on for Codex only.
pub(super) fn sync(app: &Arc<App>) {
    let Some(accounts) = accounts(app) else {
        return;
    };
    let now = openremote_core::now_ms();
    let mut to_list = Vec::new();
    {
        let mut store = lock_recovering(&app.store);
        for (id, account) in accounts.iter().filter(|(_, account)| account.ready) {
            let known = store.connection(id).ok();
            let unlisted = known.is_none_or(|connection| connection.models.is_empty());
            to_list.push((id.clone(), if unlisted { RETRY_MS } else { LISTED_MS }));
            if known.is_none() {
                if let Err(e) = store.put_connection(connection(id, &account.label), None) {
                    eprintln!("warning: a ChatGPT connection could not be saved: {e}");
                }
            }
        }
    }
    for (id, holds) in to_list {
        {
            let mut asked = lock_recovering(&app.models.plans.0);
            if asked.get(&id).is_some_and(|at| now - at < holds) {
                continue;
            }
            asked.insert(id.clone(), now);
        }
        let app = Arc::clone(app);
        tokio::spawn(async move {
            let Ok(mut models) = list(&app, &id).await else {
                return;
            };
            let same = {
                let store = lock_recovering(&app.store);
                store.connection(&id).is_ok_and(|connection| {
                    keep_known(&connection.models, &mut models);
                    connection.models == models
                })
            };
            // Saying it changed makes every console ask again.
            if !models.is_empty() && !same {
                change(&app, &id, |connection| connection.models = models);
            }
        });
    }
}

/// What was found out about a model stays when the list is read again.
fn keep_known(old: &[ConnectionModel], models: &mut [ConnectionModel]) {
    for model in models {
        if let Some(old) = old.iter().find(|old| old.id == model.id) {
            model.model_type = old.model_type;
            if !model.tested {
                model.tested = old.tested;
                model.tools = old.tools;
            }
        }
    }
}

fn connection(id: &str, label: &str) -> Connection {
    Connection {
        id: id.to_string(),
        name: "ChatGPT".to_string(),
        kind: ConnectionKind::Chatgpt,
        base_url: None,
        models_path: None,
        default_model: None,
        auth_kind: EndpointAuthKind::None,
        has_key: false,
        account_id: Some(id.to_string()),
        account_label: Some(label.to_string()),
        enabled: true,
        formats: vec![WireFormat::Responses],
        models: Vec::new(),
        apps: BTreeMap::from([(
            "codex".to_string(),
            AppUse {
                enabled: true,
                state: AppState::Ready,
                ..AppUse::default()
            },
        )]),
        last_check: None,
        tool_formats: Vec::new(),
        address_from_peer: false,
        created_at: 0,
        updated_at: 0,
    }
}

/// Changes the record, if it is still there.
pub(super) fn change(app: &App, id: &str, edit: impl FnOnce(&mut Connection)) {
    let saved = {
        let mut store = lock_recovering(&app.store);
        let Ok(mut connection) = store.connection(id).cloned() else {
            return;
        };
        edit(&mut connection);
        store.put_connection(connection, None)
    };
    match saved {
        Ok(_) => app.notify_data_changed("connections", None),
        Err(e) => eprintln!("warning: a model connection could not be saved: {e}"),
    }
}

async fn list(app: &App, id: &str) -> Result<Vec<ConnectionModel>, SupervisorError> {
    let models = app.supervisor.plan_models(id).await?;
    Ok(models
        .into_iter()
        .map(|model| ConnectionModel {
            name: model.display_name.unwrap_or_else(|| model.model.clone()),
            reasoning_efforts: model.reasoning_efforts,
            ..super::listing::unlisted(&model.model)
        })
        .collect())
}

/// What the console sees. The Apps' states follow from what RMA supports and
/// whether sharing is on, so they are never read from the record.
pub(super) fn view(
    app: &App,
    connection: &Connection,
    accounts: Option<&HashMap<String, Account>>,
) -> ConnectionView {
    let mut view = connection.view();
    let sharing = app.models.sharing.view();
    let mut signed_out = false;
    if let Some(accounts) = accounts {
        match accounts.get(&connection.id) {
            Some(account) => {
                view.account_label = Some(account.label.clone());
                signed_out = !account.ready;
            }
            None => signed_out = true,
        }
    }
    if signed_out {
        view.last_check = Some(LastCheck {
            ok: false,
            failed_step: Some("key".to_string()),
            message: None,
            at: view.updated_at,
        });
    }
    let failed = view.last_check.as_ref().filter(|check| !check.ok).cloned();
    for (id, _) in APPS {
        let supported = WORKS_IN.into_iter().find(|(app, _)| *app == id);
        let (state, reason) = match supported {
            _ if id != "codex" && !sharing.on => {
                let words = if id == "opencode" {
                    "Sign in to ChatGPT inside OpenCode"
                } else {
                    sharing.reason.unwrap_or(NOT_YET)
                };
                (AppState::Unsupported, Some(words.to_string()))
            }
            None => (AppState::Unsupported, Some(NOT_YET.to_string())),
            Some(_) if failed.is_some() => {
                let step = failed
                    .as_ref()
                    .and_then(|check| check.failed_step.as_deref());
                let words = if step == Some("key") {
                    "ChatGPT needs you to sign in again.".to_string()
                } else {
                    super::failed_reason(step, &view.name)
                };
                (AppState::Failed, Some(words))
            }
            Some((_, state)) => (state, None),
        };
        let used = view.apps.entry(id.to_string()).or_default();
        used.state = state;
        used.reason = reason;
    }
    super::refuse_other_apps(&mut view);
    view
}

/// Checks a plan with the same steps as a server. It costs one test message,
/// or two when the model does not use the tool.
pub(super) async fn run(app: Arc<App>, check: Arc<Check>, id: String, picked: Option<String>) {
    let mut models = Vec::new();
    let one_model = picked.is_some();
    let result = examine(&app, &check, &id, picked, &mut models).await;
    let failure = result.err();
    check.close(failure.as_ref());
    change(&app, &id, |connection| {
        keep_known(&connection.models, &mut models);
        if !models.is_empty() {
            connection.models = models;
        }
        connection.last_check = Some(check_after(
            connection.last_check.take(),
            one_model,
            failure.as_ref(),
        ));
    });
    check.finish(None);
}

async fn examine(
    app: &App,
    check: &Check,
    id: &str,
    picked: Option<String>,
    models: &mut Vec<ConnectionModel>,
) -> Result<(), Failure> {
    check.run("reach");
    // Reads the sign-in, renews it if it is old, and does not keep it.
    let token = app.supervisor.plan_token(id).await.map_err(|error| {
        let message = error.to_string();
        let signed_out = message.contains("Reconnect");
        Failure::at(if signed_out { "key" } else { "reach" }, message)
    })?;
    let listed = match crate::siwc::models(token.expose_secret()).await {
        Ok(listed) => listed,
        Err(crate::siwc::Error::Unavailable) => {
            return Err(Failure::at("reach", "Could not reach ChatGPT."));
        }
        Err(error) => {
            check.pass("reach");
            return Err(Failure::at("key", error.to_string()));
        }
    };
    check.pass("reach");
    check.pass("key");
    check.run("models");
    *models = listed
        .into_iter()
        .map(|model| ConnectionModel {
            name: model.display_name,
            reasoning_efforts: model.reasoning_efforts,
            ..super::listing::unlisted(&model.slug)
        })
        .collect();
    let Some(model) = picked.or_else(|| models.first().map(|model| model.id.clone())) else {
        return Err(Failure::at("models", "It answered with an empty list."));
    };
    check.pass("models");
    check.run("reply");
    let answer = ask(
        app,
        token.expose_secret(),
        probe::tool(Format::Responses, &model),
    )
    .await?;
    if !answer.replied() {
        return Err(Failure::at("reply", "The test message got no answer."));
    }
    check.pass("reply");
    check.run("tools");
    let used = answer.used_tool();
    if let Some(tested) = models.iter_mut().find(|known| known.id == model) {
        tested.tested = true;
        tested.tools = Some(used);
    }
    if !used {
        return Err(Failure::at("tools", super::check::NO_TOOL));
    }
    check.pass("tools");
    Ok(())
}

async fn ask(
    app: &App,
    token: &str,
    request: probe::ProbeRequest,
) -> Result<probe::ProbeAnswer, Failure> {
    let failed = |message: String| Failure::at("reply", message);
    let root = ApiRoot::saved(PLAN_API).map_err(|error| failed(error.to_string()))?;
    let prepared = plan::prepare(request.body).map_err(|error| failed(error.message))?;
    let bearer = format!("Bearer {token}");
    let answer = app
        .models
        .http
        .request_within(
            super::check::MODEL_PATIENCE,
            "POST",
            &root.url(request.path),
            &[("authorization", bearer.as_str())],
            Some(("application/json", prepared.body.to_string().into_bytes())),
        )
        .await
        .map_err(|_| failed("ChatGPT did not answer the test message.".to_string()))?;
    probe::read(Format::Responses, answer.status, &answer.body)
        .map_err(|error| failed(error.message.replace(token, "[hidden]")))
}
