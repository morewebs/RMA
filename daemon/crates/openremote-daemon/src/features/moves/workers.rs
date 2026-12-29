//! Workers on the owner's other machines: the way there, which is the way a
//! chat moves, and the way back for what they commit.
//!
//! The team decides who may start one, and with what permission
//! ([`crate::supervisor::team::far`]).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use futures_util::future::BoxFuture;
use openremote_cloud::channel::Channel;
use openremote_cloud::rpc::Request;
use openremote_core::{DeviceId, Harness, Session, SessionId, TitleSource, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::arrive::{self, Landed};
use super::parcel::{self, Chat, Manifest, Work};
use super::repo::{self, Lands, Repo};
use super::send::{self, LEAVING, PIECE, Parcel, Trip, Why, blocking, header, mesh};
use super::{Partly, Trouble, WORKER, held};
use crate::app::App;
use crate::git_place;
use crate::host::PeerOrigin;
use crate::supervisor::team::far::{
    AsLead, Brought, FarAsk, FarMachine, FarMachines, FarPlace, FarWorker, Ground, Taken,
};

/// How long a list of machines waits for each to name its Apps.
const APPS: Duration = Duration::from_secs(4);
/// Stopping a worker or removing its worktree takes a while.
const ACT: Duration = Duration::from_secs(90);
const COPY: Duration = Duration::from_secs(20);
/// A worker's work that comes at this pace or slower is not waited for.
const FETCH: Duration = Duration::from_secs(15 * 60);
/// After a start, the other machines are not there at once.
const SETTLE: Duration = Duration::from_secs(15);
/// How often the workers elsewhere are looked after.
const BEAT: Duration = Duration::from_secs(20);

pub(super) fn start_up(app: &Weak<App>) {
    if let Some(app) = app.upgrade() {
        let far = Far(Arc::downgrade(&app));
        app.supervisor.set_far_machines(Arc::new(far));
    }
    let app = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        if let Some(app) = app.upgrade() {
            app.supervisor.far_catch_up();
        }
        while let Some(app) = app.upgrade() {
            app.supervisor.far_beat().await;
            drop(app);
            tokio::time::sleep(BEAT).await;
        }
    });
}

/// What a machine is asked before a worker goes to it.
#[derive(Serialize, Deserialize)]
struct Ask {
    app: String,
    model: Option<String>,
    effort: Option<String>,
    repo: Option<Repo>,
    trail: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Answer {
    app: Harness,
    model: Option<String>,
    effort: Option<String>,
    lands: Option<Lands>,
}

/// The commits of a worker's that its lead has already.
#[derive(Serialize, Deserialize)]
struct Since {
    have: Vec<String>,
}

/// What a worker's machine has of its work. The commits follow.
#[derive(Serialize, Deserialize)]
struct Tip {
    /// None: there is no worktree any more.
    tip: Option<String>,
    /// Whether the last commit holds what the worker had not committed.
    #[serde(default)]
    uncommitted: bool,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    sha: String,
}

// ---- The lead's machine ----

struct Far(Weak<App>);

impl Far {
    fn app(&self) -> Result<Arc<App>, String> {
        self.0.upgrade().ok_or_else(|| "RMA is closing".into())
    }

    fn run<T, F>(
        &self,
        work: impl FnOnce(Arc<App>) -> F + Send + 'static,
    ) -> BoxFuture<'static, Result<T, String>>
    where
        F: Future<Output = Result<T, Trouble>> + Send + 'static,
        T: Send + 'static,
    {
        let app = self.app();
        Box::pin(async move { work(app?).await.map_err(|why| why.to_string()) })
    }
}

impl FarMachines for Far {
    fn machines(&self) -> Vec<FarMachine> {
        let Some(mesh) = self.app().ok().and_then(|app| app.cloud.mesh()) else {
            return Vec::new();
        };
        let me = mesh.me();
        mesh.peers()
            .into_iter()
            .filter(|peer| peer.kind == "machine" && peer.id != me)
            .map(|peer| FarMachine {
                id: peer.id,
                name: peer.name,
                online: peer.online,
            })
            .collect()
    }

    fn apps(&self, machine: DeviceId) -> BoxFuture<'static, Option<Vec<String>>> {
        let app = self.app();
        Box::pin(async move {
            let app = app.ok()?;
            apps_of(&app, machine).await
        })
    }

    fn look(&self, machine: DeviceId, ask: FarAsk) -> BoxFuture<'static, Result<FarPlace, String>> {
        self.run(move |app| async move {
            let glance = match &ask.folder {
                Some(folder) => Some(repo::glance(folder, ask.base.as_deref()).await?),
                None => None,
            };
            // A folder that cannot go is found out about either way.
            let shown = glance.as_ref().filter(|_| !ask.app_only);
            let question = Ask {
                app: ask.app,
                model: ask.model,
                effort: ask.effort,
                repo: shown.map(|glance| glance.repo.clone()),
                trail: shown.map_or_else(Vec::new, |glance| glance.trail.clone()),
            };
            let header = json!({"op": WORKER, "step": "look"});
            let answer: Answer = send::put(&app, machine, &header, &question).await?;
            Ok(FarPlace {
                app: answer.app,
                model: answer.model,
                effort: answer.effort,
                head: glance.as_ref().map(|glance| glance.repo.head.clone()),
                uncommitted: glance.map_or(0, |glance| glance.uncommitted),
            })
        })
    }

    fn send(&self, machine: DeviceId, worker: FarWorker) -> BoxFuture<'static, Result<(), String>> {
        self.run(move |app| async move { send_worker(&app, machine, worker).await })
    }

    fn act(
        &self,
        machine: DeviceId,
        worker: SessionId,
        act: AsLead,
    ) -> BoxFuture<'static, Result<Value, String>> {
        self.run(move |app| async move {
            let request = Request {
                method: "POST".into(),
                path: format!("/sessions/{worker}/as-lead"),
                content_type: Some("application/json".into()),
                body: serde_json::to_vec(&act).map_err(|e| Trouble::Failed(e.to_string()))?,
            };
            let response = mesh(&app)?.request(machine, request, ACT).await?;
            let said: Value = serde_json::from_slice(&response.body).unwrap_or_default();
            if response.status != 200 {
                return Err(match (response.status, said["error"].as_str()) {
                    // One that knows no far workers has no such route.
                    (404, _) => Trouble::TooOld("that machine's RMA is too old for this".into()),
                    (_, Some(why)) => Trouble::Refused(why.into()),
                    (status, None) => Trouble::Failed(format!("it answered {status}")),
                });
            }
            // What it did shows in the copy of the chat here.
            let _ = tokio::time::timeout(COPY, copy(&app, machine, worker)).await;
            Ok(said)
        })
    }

    fn fetch(
        &self,
        worker: Session,
        folder: PathBuf,
    ) -> BoxFuture<'static, Result<Option<Brought>, String>> {
        self.run(move |app| async move {
            let one = {
                let mut fetching = held(&app.moves.fetching);
                Arc::clone(fetching.entry(worker.id).or_default())
            };
            let _one = one.lock().await;
            tokio::time::timeout(FETCH, fetch(&app, &worker, &folder))
                .await
                .unwrap_or_else(|_| Err(Trouble::Offline("it took too long to come".into())))
        })
    }

    fn let_go(&self, worker: SessionId, folder: PathBuf) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            if let Some(place) = git_place::place(&folder) {
                repo::let_go(&place.main, &worker).await;
            }
        })
    }
}

async fn apps_of(app: &App, machine: DeviceId) -> Option<Vec<String>> {
    let request = Request {
        method: "GET".into(),
        path: "/capabilities".into(),
        content_type: None,
        body: Vec::new(),
    };
    let response = app.cloud.mesh()?.request(machine, request, APPS).await;
    let said: Value = serde_json::from_slice(&response.ok()?.body).ok()?;
    let apps = said["harnesses"].as_array()?.iter();
    let ready = apps.filter(|app| {
        app["available"] == true
            && app["enabled"] != false
            && (app["signed_in"] != false || app["using_api_key"] == true)
    });
    Some(
        ready
            .filter_map(|a| Some(a["id"].as_str()?.into()))
            .collect(),
    )
}

/// Brings the copy of a worker's chat up to date.
async fn copy(app: &Arc<App>, machine: DeviceId, worker: SessionId) {
    let runner = app
        .supervisor
        .session(&worker)
        .ok()
        .and_then(|w| w.executor);
    crate::sync::pull(app, machine, worker, runner.unwrap_or(machine)).await;
}

async fn send_worker(app: &Arc<App>, machine: DeviceId, worker: FarWorker) -> Result<(), Trouble> {
    let mesh = mesh(app)?;
    let glance = match &worker.folder {
        Some(folder) => Some(repo::glance(folder, worker.head.as_deref()).await?),
        None => None,
    };
    let question = Ask {
        app: worker.app.clone(),
        model: worker.model.clone(),
        effort: worker.effort.clone(),
        repo: glance.as_ref().map(|glance| glance.repo.clone()),
        trail: glance.as_ref().map_or_else(Vec::new, |g| g.trail.clone()),
    };
    let look = json!({"op": WORKER, "step": "look"});
    let answer: Answer = send::put(app, machine, &look, &question).await?;
    let have = answer.lands.and_then(|lands| lands.have);
    let work = glance.as_ref().map(|glance| Work {
        repo: glance.repo.clone(),
        changes: None,
        packed: have.as_deref() != Some(&glance.repo.head),
        have,
        base_sha: None,
        base_branch: None,
        lfs: glance.lfs,
        stays: 0,
        own_git: Vec::new(),
    });

    let dir = app.data_dir.join(LEAVING);
    openremote_core::fsx::create_private_dir(&dir)?;
    let parcel = Parcel(dir.join(format!("{}-worker.parcel", worker.id)));
    let mut manifest = Manifest {
        chat: Chat {
            id: worker.id,
            harness: worker.app,
            model: worker.model,
            effort: worker.effort,
            permission_mode: worker.permission,
            fast: false,
            title: Some(worker.order.title.clone()),
            title_source: Some(TitleSource::User),
            created_at: now_ms(),
            last_prompt_at: None,
            next_turn: 0,
        },
        from: send::my_name(&mesh),
        work: work.clone(),
        history: 0,
        pictures: Vec::new(),
        order: Some(worker.order),
    };
    let path = parcel.0.clone();
    blocking(move || parcel::write(&path, &mut manifest, &[], |_| Ok(None))).await??;
    if let (Some(glance), Some(work)) = (&glance, work.filter(|work| work.packed)) {
        let end = File::options().append(true).open(&parcel.0)?;
        repo::pack(&glance.top, &work, end).await?;
    }
    send::fits(&parcel.0)?;

    let path = parcel.0.clone();
    let (size, sha) = blocking(move || parcel::measure(&path)).await??;
    let trip = Trip {
        app,
        mesh: &mesh,
        id: worker.id,
        why: Why::Worker(&*worker.called_off),
        chat: worker.id,
        machine,
        size,
        sha: sha.clone(),
    };
    if let Err(why) = trip.there(&parcel.0).await {
        let chat = worker.id;
        send::never_mind(app, WORKER, chat, Partly { machine, sha, chat });
        return Err(why);
    }
    // The lead is told of a worker it can read. One whose copy takes longer
    // comes with the next look at that machine.
    for wait in [0, 1, 3] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        copy(app, machine, worker.id).await;
        if app.supervisor.session(&worker.id).is_ok() {
            break;
        }
    }
    app.notify_data_changed("sessions", None);
    Ok(())
}

async fn fetch(
    app: &Arc<App>,
    worker: &Session,
    folder: &Path,
) -> Result<Option<Brought>, Trouble> {
    let machine = worker.executor;
    let machine = machine.ok_or_else(|| Trouble::Unknown("it runs on no machine".into()))?;
    let link = worker.parent.as_ref();
    let base = link.and_then(|link| link.worktree_base.clone());
    let branch = link.and_then(|link| link.worktree_branch.clone());
    let place = git_place::place(folder);
    let main = place.ok_or(Trouble::NoGit)?.main;
    let before = repo::last_brought(&main, &worker.id).await;
    let since = Since {
        have: before.iter().chain(&base).cloned().collect(),
    };
    let ask = serde_json::to_vec(&since).map_err(|e| Trouble::Failed(e.to_string()))?;

    let header = header(WORKER, "work", worker.id);
    let mut channel = mesh(app)?.open_channel(machine, &header).await?;
    let _ = channel.sender.send(&ask).await;
    let _ = channel.sender.end();
    let said: Tip = send::said(channel.receiver.head().await?.unwrap_or_default())?;
    let Some(tip) = said.tip.filter(|tip| base.as_ref() != Some(tip)) else {
        return Ok(None);
    };
    let commits = if said.size > 0 {
        if said.size > arrive::MAX_PARCEL {
            return Err(Trouble::Failed("its commits are too large to bring".into()));
        }
        let dir = app.data_dir.join(LEAVING);
        openremote_core::fsx::create_private_dir(&dir)?;
        let pack = Parcel(dir.join(format!("{}-back.pack", worker.id)));
        let mut file = tokio::fs::File::create(&pack.0).await?;
        openremote_core::fsx::restrict(&pack.0)?;
        let mut at = 0;
        while let Some(bytes) = channel.receiver.receive().await? {
            at += bytes.len() as u64;
            if at > said.size {
                return Err(Trouble::Failed("more came than was announced".into()));
            }
            file.write_all(&bytes).await?;
        }
        file.sync_all().await?;
        drop(file);
        let path = pack.0.clone();
        if blocking(move || parcel::measure(&path)).await?? != (said.size, said.sha) {
            return Err(Trouble::Failed("its commits arrived damaged".into()));
        }
        Some(pack)
    } else {
        None
    };
    let pack = commits.as_ref().map(|pack| File::open(&pack.0));
    let pack = pack.transpose()?;
    let (at, is_branch) = repo::bring_in(&main, &worker.id, &tip, branch.as_deref(), pack).await?;
    Ok(Some(Brought {
        at,
        is_branch,
        uncommitted: said.uncommitted,
    }))
}

// ---- The worker's machine ----

/// Whether a worker could start here, and what it would find.
pub(super) async fn look(app: &Arc<App>, mut channel: Channel) {
    let looked = async {
        let ask: Ask = arrive::asked(&mut channel).await?;
        let here = mesh(app).map(|mesh| send::my_name(&mesh))?;
        let (model, effort) = (ask.model.as_deref(), ask.effort.as_deref());
        let (found, model, effort) = app
            .supervisor
            .could_take(&ask.app, model, effort, &here)
            .await?;
        let lands = match &ask.repo {
            Some(repo) => Some(arrive::find(app, repo, &ask.trail).await?),
            None => None,
        };
        Ok(Answer {
            app: found,
            model,
            effort,
            lands,
        })
    };
    let answer: Result<Answer, Trouble> = looked.await;
    let answer = match answer {
        Ok(answer) => serde_json::to_value(answer).unwrap_or_default(),
        Err(why) => arrive::refusal(&why),
    };
    let _ = channel.sender.head(&answer);
}

/// Lays out what a worker needs, and starts it.
pub(super) async fn take(
    app: &Arc<App>,
    chat: SessionId,
    (me, from): (DeviceId, DeviceId),
    opened: parcel::Opened,
    journal: &Path,
) -> Result<Landed, Trouble> {
    let parcel::Opened { manifest, rest, .. } = opened;
    let was = manifest.chat;
    let order = manifest
        .order
        .ok_or_else(|| Trouble::Failed("that is no worker".into()))?;
    arrive::has_app(app, &was.harness, &was.harness)?;
    let (ground, new) = match &manifest.work {
        Some(work) => {
            let lands = arrive::lands(app, work).await?;
            let begun = |laid: &repo::Laid| arrive::write_down(journal, laid);
            let (main, new) = repo::ready(work, lands, rest, begun).await?;
            let ground = Ground {
                main,
                head: work.repo.head.clone(),
                inside: work.repo.inside(),
                lfs: work.lfs,
            };
            (Some(ground), new)
        }
        None => (None, None),
    };
    let taken = Taken {
        id: chat,
        app: was.harness,
        model: was.model,
        effort: was.effort,
        permission: was.permission_mode,
        order,
        from,
        from_name: manifest.from,
        me,
        ground,
    };
    match app.supervisor.take_worker(taken).await {
        Ok(folder) => {
            if let Some(new) = new {
                let _ = app.supervisor.save_project(vec![new.top]);
            }
            Ok(Landed { chat, folder })
        }
        Err(why) => {
            if let Some(new) = new {
                new.take_back().await;
            }
            Err(Trouble::Failed(why))
        }
    }
}

/// Gives the machine of a lead what its worker here committed and changed.
pub(super) async fn give(
    app: &Arc<App>,
    peer: DeviceId,
    worker: Option<SessionId>,
    mut channel: Channel,
) {
    let given = async {
        let since: Since = arrive::asked(&mut channel).await?;
        let worker = worker.ok_or_else(|| Trouble::Unknown("no such worker".into()))?;
        let nothing = Tip {
            tip: None,
            uncommitted: false,
            size: 0,
            sha: String::new(),
        };
        let Some(top) = app.supervisor.work_for(peer, &worker) else {
            return Ok((nothing, None));
        };
        let (head, changes) = repo::tip(&app.data_dir, &top).await?;
        let uncommitted = changes.is_some();
        let tip = changes.unwrap_or(head);
        if since.have.contains(&tip) {
            let tip = Tip {
                tip: Some(tip),
                uncommitted,
                ..nothing
            };
            return Ok((tip, None));
        }
        let dir = app.data_dir.join(LEAVING);
        openremote_core::fsx::create_private_dir(&dir)?;
        let name = format!("{worker}-{}.pack", uuid::Uuid::new_v4().simple());
        let pack = Parcel(dir.join(name));
        let out = File::create(&pack.0)?;
        openremote_core::fsx::restrict(&pack.0)?;
        repo::pack_since(&top, &tip, &since.have, out).await?;
        let path = pack.0.clone();
        let (size, sha) = blocking(move || parcel::measure(&path)).await??;
        let tip = Tip {
            tip: Some(tip),
            uncommitted,
            size,
            sha,
        };
        Ok::<_, Trouble>((tip, Some(pack)))
    };
    let (tip, pack) = match given.await {
        Ok(given) => given,
        Err(why) => {
            let _ = channel.sender.head(&arrive::refusal(&why));
            return;
        }
    };
    if channel.sender.head(&json!(tip)).is_err() {
        return;
    }
    let Some(pack) = pack else { return };
    channel.sender.bulk();
    let Ok(mut file) = tokio::fs::File::open(&pack.0).await else {
        return;
    };
    let mut piece = vec![0; PIECE];
    loop {
        match file.read(&mut piece).await {
            Ok(0) => break,
            Ok(count) if channel.sender.send(&piece[..count]).await.is_ok() => {}
            _ => return,
        }
    }
    let _ = channel.sender.end();
}

/// The machine of a lead has a worker here do something. Only for another
/// machine: a lead here has its tools for it.
pub(super) async fn as_lead(
    State(app): State<Arc<App>>,
    origin: Option<Extension<PeerOrigin>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(ask): Json<AsLead>,
) -> Response {
    let Some(Extension(PeerOrigin(peer))) = origin else {
        let why = json!({"error": "only for the machine of a worker's lead"});
        return (StatusCode::FORBIDDEN, Json(why)).into_response();
    };
    let Some(id) = SessionId::parse(&id) else {
        let why = json!({"error": "that is no chat"});
        return (StatusCode::BAD_REQUEST, Json(why)).into_response();
    };
    // It goes on when the link drops half way.
    let done = tokio::spawn(async move { app.supervisor.as_lead(peer.device_id, &id, ask).await });
    match done.await {
        Ok(said) => Json(said).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
