//! What a chat may ask of machine setup, while the user lets chats add servers
//! (Settings > Context): to set up one host, and how that is going. `rma-cli
//! server` asks for it.
//!
//! The chat's id says whose run it is. It is no credential: whoever has this
//! computer's token has every route here.

use super::*;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/machine-setup/agent/{chat}/available", get(available))
        .route("/machine-setup/agent/{chat}/runs", post(start))
        .route("/machine-setup/agent/{chat}/runs/{id}", get(read))
}

/// The chat in the path, if it may set up servers now.
fn eligible(app: &App, chat: &str) -> Option<SessionId> {
    SessionId::parse(chat).filter(|chat| app.supervisor.allows_server_setup(chat))
}

fn unavailable() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "this chat cannot add servers. The user can allow it in RMA, in Settings > Context",
    )
}

/// What a chat is told of its run: nothing the host said, no key and no
/// enrollment.
fn view(run: &Run) -> Response {
    let mut said = json!({ "id": run.id, "host": run.host, "state": run.state });
    if let Some(problem) = run.problem {
        said["problem"] = json!(problem);
    }
    if let Some(device) = run.device_id {
        said["device_id"] = json!(device);
    }
    Json(said).into_response()
}

async fn available(State(app): State<Arc<App>>, AxumPath(chat): AxumPath<String>) -> Response {
    match eligible(&app, &chat) {
        Some(_) => Json(json!({ "available": true })).into_response(),
        None => unavailable(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentStart {
    host: String,
    #[serde(default)]
    apps: Vec<String>,
}

async fn start(
    State(app): State<Arc<App>>,
    Extension(setup): Extension<Arc<Setup>>,
    AxumPath(chat): AxumPath<String>,
    Json(body): Json<AgentStart>,
) -> Response {
    let Some(chat) = eligible(&app, &chat) else {
        return unavailable();
    };
    let account = (setup.account)(&app);
    if let Err(refused) = checked(account.as_ref(), vec![body.host.clone()], &body.apps) {
        return *refused;
    }
    begin_for(&setup, &account, chat, body.host, body.apps)
}

/// Starts `host` for a chat. Asked again for the same, it is the same run.
/// What somebody else has under way on that host is never replaced.
fn begin_for(
    setup: &Arc<Setup>,
    account: &Arc<dyn account::Account>,
    chat: SessionId,
    host: String,
    apps: Vec<String>,
) -> Response {
    let mut runs = setup.runs();
    let under_way = runs
        .iter()
        .find(|run| run.host == host && !run.state.ended());
    if let Some(run) = under_way {
        if run.chat == Some(chat) && run.apps == apps {
            return view(run);
        }
        return error(
            StatusCode::CONFLICT,
            "that host is already being set up. Machines in RMA shows it",
        );
    }
    runs.retain(|run| run.host != host);
    let mut run = Run::new(host, apps);
    run.chat = Some(chat);
    flow::spawn(setup, account, &mut run, flow::Begin::Connecting);
    let said = view(&run);
    runs.push(run);
    said
}

async fn read(
    State(app): State<Arc<App>>,
    Extension(setup): Extension<Arc<Setup>>,
    AxumPath((chat, id)): AxumPath<(String, Uuid)>,
) -> Response {
    let Some(chat) = eligible(&app, &chat) else {
        return unavailable();
    };
    let runs = setup.runs();
    match runs
        .iter()
        .find(|run| run.id == id && run.chat == Some(chat))
    {
        Some(run) => view(run),
        None => no_such_run(),
    }
}
