//! The end a chat comes to. A parcel is kept until it is whole, then laid out:
//! the project first, and the chat last, so that nothing half made shows.

use std::fs::File;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openremote_cloud::PeerContext;
use openremote_cloud::channel::Channel;
use openremote_core::blobs::Blobs;
use openremote_core::{DeviceId, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::parcel::{self, Manifest, Work};
use super::repo::{self, How, Laid, Lands, Placed, Repo};
use super::send::{blocking, sweep};
use super::{Trouble, WORKER, held, workers};
use crate::app::App;
use crate::chat_git;
use crate::features::audit;
use crate::supervisor::Arrived;

const ARRIVING: &str = "arrivals";
const MAX_ASK: usize = 256 * 1024;
/// The unsaved files that may go along, the pictures and the commits.
pub(super) const MAX_PARCEL: u64 = 3 * 1024 * 1024 * 1024;
/// A parcel nobody finished sending.
const FORGOTTEN: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// What a machine is asked before anything is sent.
#[derive(Serialize, Deserialize)]
pub(super) struct Ask {
    pub app: String,
    pub app_name: String,
    pub repo: Option<Repo>,
    /// The project's latest commits, newest first.
    pub trail: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Answer {
    /// Whether the chat's App can be used there without signing in first.
    pub signed_in: bool,
    pub lands: Option<Lands>,
}

/// The chat as it is there now.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Landed {
    pub chat: SessionId,
    pub folder: Option<PathBuf>,
}

pub(super) fn refusal(why: &Trouble) -> Value {
    let words = match why {
        // The other end puts its own sentence around the name.
        Trouble::NoApp(name) => name.clone(),
        why => why.to_string(),
    };
    json!({"code": why.code(), "error": words})
}

/// Takes a channel of a device that has a chat for this one.
pub(crate) fn serve(app: &Arc<App>, peer: &PeerContext, header: &Value, channel: Channel) {
    let from = peer.device_id;
    let id = |field: &str| header[field].as_str().and_then(SessionId::parse);
    let (was, chat) = (id("chat"), id("as"));
    let step = header["step"].as_str().unwrap_or_default().to_string();
    let coming = chat.filter(|_| step == "send");
    let worker = header["op"] == WORKER;
    // Only a chat is let in once by the person at this computer: a worker
    // runs an agent here.
    let expected = !worker && was.is_some_and(|was| app.moves.expects(from, was, coming));
    let refused = crate::http::not_driven_by(app, Some(&from)).filter(|_| !expected);
    let refused = refused.map(|(_, said)| said["error"].as_str().unwrap_or_default().to_string());
    let app = Arc::clone(app);
    let coming = Coming {
        from,
        was,
        chat,
        worker,
        size: header["size"].as_u64().unwrap_or(u64::MAX),
        sha: header["sha"].as_str().unwrap_or_default().to_string(),
    };
    tokio::spawn(async move {
        // What became of a chat is told to whoever sent it, also when nothing
        // more is taken from them.
        if let ("send" | "there", Some(chat)) = (step.as_str(), chat) {
            // A chat being laid out is waited for: this may be the same one.
            drop(app.moves.opening.lock().await);
            let landed = here(&app, chat);
            if landed.is_some() || step == "there" {
                let _ = channel.sender.head(&json!({"landed": landed}));
                return;
            }
        }
        if let Some(why) = refused {
            let _ = channel.sender.head(&refusal(&Trouble::Refused(why)));
            return;
        }
        match step.as_str() {
            "look" if worker => workers::look(&app, channel).await,
            "work" if worker => workers::give(&app, from, was, channel).await,
            "look" => look(&app, channel).await,
            "send" => take(&app, coming, channel).await,
            "drop" => drop_rest(&app, &coming, &channel),
            _ => channel.sender.refuse("not supported"),
        }
    });
}

/// The rest of a parcel does not come.
fn drop_rest(app: &App, coming: &Coming, channel: &Channel) {
    if let Some(chat) = coming.chat {
        // The connection that brings it ends with this.
        held(&app.moves.receiving).remove(&chat);
        let parts = format!("{chat}-");
        for entry in files(app) {
            if entry.file_name().to_string_lossy().starts_with(&parts) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Some(was) = coming.was {
        app.moves.no_longer_expects(coming.from, was);
    }
    let _ = channel.sender.head(&json!({}));
}

fn files(app: &App) -> impl Iterator<Item = std::fs::DirEntry> {
    let dir = std::fs::read_dir(app.data_dir.join(ARRIVING));
    dir.into_iter().flatten().flatten()
}

/// Parcels nobody finished sending.
pub(super) fn forget(app: &App) {
    sweep(&app.data_dir.join(ARRIVING), FORGOTTEN);
}

/// Takes back what was half laid out when RMA stopped.
pub(super) async fn tidy(app: &Arc<App>) {
    let _one = app.moves.opening.lock().await;
    for entry in files(app) {
        let path = entry.path();
        if path.extension().is_none_or(|kind| kind != "json") {
            continue;
        }
        let chat = path.file_stem().and_then(|name| name.to_str());
        let laid = std::fs::read(&path).ok();
        let laid = laid.and_then(|raw| serde_json::from_slice::<Laid>(&raw).ok());
        if let Some((chat, laid)) = chat.and_then(SessionId::parse).zip(laid) {
            if app.supervisor.session(&chat).is_err() {
                laid.take_back_later().await;
                let _ = chat_git::drop_record(&app.data_dir, &chat);
                let _ = app.supervisor.blobs().release(chat);
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    forget(app);
}

/// What the other machine asks, all of it.
pub(super) async fn asked<T: for<'a> Deserialize<'a>>(channel: &mut Channel) -> Result<T, Trouble> {
    let mut asked = Vec::new();
    while let Some(bytes) = channel.receiver.receive().await? {
        asked.extend(bytes);
        if asked.len() > MAX_ASK {
            return Err(Trouble::Failed("that is too much to ask".into()));
        }
    }
    serde_json::from_slice(&asked)
        .map_err(|_| Trouble::Failed("that is not a question about a chat".into()))
}

async fn look(app: &Arc<App>, mut channel: Channel) {
    let looked = async {
        let ask: Ask = asked(&mut channel).await?;
        let signed_in = has_app(app, &ask.app, &ask.app_name)?;
        let lands = match &ask.repo {
            Some(repo) => Some(find(app, repo, &ask.trail).await?),
            None => None,
        };
        Ok(Answer { signed_in, lands })
    };
    let answer = match looked.await {
        Ok(answer) => serde_json::to_value(answer).unwrap_or_default(),
        Err(why) => refusal(&why),
    };
    let _ = channel.sender.head(&answer);
}

/// Whether the App is signed in here, if it is here at all.
pub(super) fn has_app(app: &App, id: &str, name: &str) -> Result<bool, Trouble> {
    let apps = app.supervisor.harnesses();
    let found = apps.iter().find(|a| a.id == id && a.available && a.enabled);
    let found = found.ok_or_else(|| Trouble::NoApp(name.into()))?;
    Ok(found.signed_in != Some(false) || found.using_api_key)
}

pub(super) async fn find(app: &App, repo: &Repo, trail: &[String]) -> Result<Lands, Trouble> {
    let sessions = app.supervisor.sessions();
    let projects = app.supervisor.projects();
    let mut folders: Vec<PathBuf> = projects.into_iter().flat_map(|p| p.folders).collect();
    let home = usual_home(&folders);
    folders.extend(sessions.iter().filter_map(|s| s.workspace.clone()));
    folders.sort();
    folders.dedup();
    let busy = |main: &Path| {
        let inside = |s: &&openremote_core::Session| {
            s.status.is_alive() && s.workspace.as_ref().is_some_and(|w| w.starts_with(main))
        };
        sessions.iter().any(|s| inside(&s))
    };
    Ok(repo::find(repo, trail, folders, &home, busy).await?)
}

/// The folder most projects here are in.
pub(super) fn usual_home(projects: &[PathBuf]) -> PathBuf {
    let parents: Vec<&Path> = projects.iter().filter_map(|p| p.parent()).collect();
    let count = |parent: &Path| parents.iter().filter(|p| **p == parent).count();
    let usual = parents.iter().rev().max_by_key(|parent| count(parent));
    usual.map_or_else(crate::supervisor::Supervisor::home_dir, |p| p.to_path_buf())
}

/// A parcel as its sender announces it.
struct Coming {
    from: DeviceId,
    /// The id it has there.
    was: Option<SessionId>,
    /// The id of the chat it becomes.
    chat: Option<SessionId>,
    /// It comes as a worker.
    worker: bool,
    size: u64,
    sha: String,
}

async fn take(app: &Arc<App>, coming: Coming, mut channel: Channel) {
    let refuse = |channel: Channel, why: &Trouble| {
        let _ = channel.sender.head(&refusal(why));
    };
    let Some(chat) = coming.chat.filter(|_| Blobs::is_name(&coming.sha)) else {
        return refuse(channel, &Trouble::Failed("that is not a chat".into()));
    };
    if coming.size > MAX_PARCEL {
        return refuse(channel, &Trouble::Failed("the chat is too large".into()));
    }
    let received = async {
        let dir = app.data_dir.join(ARRIVING);
        openremote_core::fsx::create_private_dir(&dir)?;
        let path = dir.join(format!("{chat}-{}.part", &coming.sha[..16]));
        receive(app, &path, chat, coming.size, &mut channel).await?;
        Ok::<_, Trouble>(path)
    };
    let opened = match received.await {
        Ok(path) => {
            let opened = open(app, &path, chat, &coming).await;
            let _ = std::fs::remove_file(&path);
            opened
        }
        // The sender goes on later, where this stopped.
        Err(Trouble::Offline(_)) => return,
        Err(why) => Err(why),
    };
    let device = coming.from.to_string();
    let (outcome, target) = match &opened {
        Ok(landed) => ("allowed", landed.folder.as_deref()),
        Err(_) => ("failed", None),
    };
    let target = target.map_or_else(|| chat.to_string(), |folder| folder.display().to_string());
    audit::note(app, Some(&device), "moves", "arrive", &target, outcome);
    let answer = match opened {
        Ok(landed) => {
            if let Some(was) = coming.was {
                app.moves.no_longer_expects(coming.from, was);
            }
            app.notify_data_changed("sessions", None);
            json!(landed)
        }
        Err(why) => refusal(&why),
    };
    if channel
        .sender
        .send(answer.to_string().as_bytes())
        .await
        .is_ok()
    {
        let _ = channel.sender.end();
    }
}

fn here(app: &App, chat: SessionId) -> Option<Landed> {
    let session = app.supervisor.session(&chat).ok()?;
    // Never a word about one that no other device knows of.
    session.executor?;
    Some(Landed {
        chat,
        folder: session.workspace,
    })
}

/// Brings the file at `path` to `size` bytes. A second connection for the same
/// chat takes over from the first, which may not know yet that it is dead.
async fn receive(
    app: &App,
    path: &Path,
    chat: SessionId,
    size: u64,
    channel: &mut Channel,
) -> Result<(), Trouble> {
    let (mut file, mut at, turn) = {
        let mut receiving = held(&app.moves.receiving);
        let turn = receiving.get(&chat).map_or(0, |turn| turn + 1);
        receiving.insert(chat, turn);
        let mut file = File::options().create(true).append(true).open(path)?;
        openremote_core::fsx::restrict(path)?;
        let mut at = file.metadata()?.len();
        if at > size {
            file.set_len(0)?;
            file.rewind()?;
            at = 0;
        }
        (file, at, turn)
    };
    channel.sender.head(&json!({"at": at}))?;
    while let Some(bytes) = channel.receiver.receive().await? {
        at += bytes.len() as u64;
        if at > size {
            return Err(Trouble::Failed("more arrived than was announced".into()));
        }
        let receiving = held(&app.moves.receiving);
        if receiving.get(&chat) != Some(&turn) {
            return Err(Trouble::Offline("another connection took over".into()));
        }
        file.write_all(&bytes)?;
    }
    if at < size {
        return Err(Trouble::Offline("the sender stopped".into()));
    }
    file.sync_all()?;
    held(&app.moves.receiving).remove(&chat);
    Ok(())
}

async fn open(
    app: &Arc<App>,
    path: &Path,
    chat: SessionId,
    coming: &Coming,
) -> Result<Landed, Trouble> {
    let _one = app.moves.opening.lock().await;
    if let Some(landed) = here(app, chat) {
        return Ok(landed);
    }
    let me = app.cloud.device_id();
    let me = me.ok_or_else(|| Trouble::Failed("this machine left the account".into()))?;
    let whole = path.to_path_buf();
    let (size, sha) = blocking(move || parcel::measure(&whole)).await??;
    if size != coming.size || sha != coming.sha {
        return Err(Trouble::Failed(
            "the chat arrived damaged; try again".into(),
        ));
    }
    let (blobs, from) = (app.supervisor.blobs(), path.to_path_buf());
    let opened = blocking(move || {
        parcel::open(&from, |picture, bytes| {
            blobs.put(&picture.sha, &picture.mime, bytes, chat)
        })
    })
    .await?;
    let made = match opened {
        Ok(opened) if opened.manifest.order.is_some() != coming.worker => {
            Err(Trouble::Failed("that is not what was announced".into()))
        }
        Ok(opened) => lay_out(app, chat, (me, coming.from), opened).await,
        Err(why) => Err(why.into()),
    };
    if made.is_err() {
        let _ = app.supervisor.blobs().release(chat);
    }
    made
}

/// Lays a parcel out. What was put where is written down until the chat is
/// there, for the case that RMA stops half way.
async fn lay_out(
    app: &Arc<App>,
    chat: SessionId,
    (me, peer): (DeviceId, DeviceId),
    opened: parcel::Opened,
) -> Result<Landed, Trouble> {
    let journal = app.data_dir.join(ARRIVING).join(format!("{chat}.json"));
    let made = if opened.manifest.order.is_some() {
        workers::take(app, chat, (me, peer), opened, &journal).await
    } else {
        lay_out_as(app, chat, me, opened, &journal).await
    };
    let _ = std::fs::remove_file(&journal);
    made
}

/// Where it was when the sender asked, unless that changed since.
pub(super) async fn lands(app: &App, work: &Work) -> Result<Lands, Trouble> {
    let trail: Vec<String> = [&work.repo.head]
        .into_iter()
        .chain(&work.have)
        .cloned()
        .collect();
    let lands = find(app, &work.repo, &trail).await?;
    if work.have.is_some() && lands.how == How::New {
        return Err(Trouble::Failed(
            "the project is no longer where it was on that machine; try again".into(),
        ));
    }
    Ok(lands)
}

pub(super) fn write_down(journal: &Path, laid: &Laid) -> Result<(), String> {
    let raw = serde_json::to_vec(laid).map_err(|e| e.to_string())?;
    openremote_core::fsx::write_private(journal, &raw).map_err(|e| e.to_string())
}

async fn lay_out_as(
    app: &Arc<App>,
    chat: SessionId,
    me: DeviceId,
    opened: parcel::Opened,
    journal: &Path,
) -> Result<Landed, Trouble> {
    let parcel::Opened {
        manifest,
        events,
        rest,
    } = opened;
    has_app(app, &manifest.chat.harness, &manifest.chat.harness)?;
    let placed = match &manifest.work {
        Some(work) => {
            let lands = lands(app, work).await?;
            let begun = |laid: &Laid| write_down(journal, laid);
            Some(repo::place(&app.data_dir, work, lands, rest, begun).await?)
        }
        None => None,
    };
    let note = note(&manifest, placed.as_ref());
    let folder = placed.as_ref().map(|placed| placed.start.clone());
    let was = manifest.chat;
    let arrived = Arrived {
        id: chat,
        harness: was.harness,
        workspace: folder.clone(),
        model: was.model,
        effort: was.effort,
        permission_mode: was.permission_mode,
        fast: was.fast,
        title: was.title,
        title_source: was.title_source,
        created_at: was.created_at,
        last_prompt_at: was.last_prompt_at,
        next_turn: was.next_turn,
        events,
        note,
    };
    let record = placed
        .as_ref()
        .and_then(|placed| placed.laid.record.clone());
    let kept = match record {
        Some(record) => chat_git::put_record(&app.data_dir, &chat, record).map_err(Trouble::from),
        None => Ok(()),
    };
    let made = kept.and_then(|()| Ok(app.supervisor.arrive(arrived, me)?));
    if let Err(why) = made {
        if let Some(placed) = &placed {
            placed.laid.take_back().await;
            let _ = chat_git::drop_record(&app.data_dir, &chat);
        }
        return Err(why);
    }
    if let Some(new) = placed.filter(|placed| placed.laid.how == How::New) {
        // Already one of the projects here, or it becomes one.
        let _ = app.supervisor.save_project(vec![new.laid.top]);
    }
    Ok(Landed { chat, folder })
}

/// What the chat says under its history.
fn note(manifest: &Manifest, placed: Option<&Placed>) -> String {
    let from = &manifest.from;
    let mut said = format!("Moved here from {from}.");
    let (Some(placed), Some(work)) = (placed, &manifest.work) else {
        return said;
    };
    let folder = placed.start.display();
    let branch = placed.branch.as_deref();
    let on = branch.map_or_else(String::new, |branch| format!(", on branch {branch}"));
    said.push_str(&match placed.laid.how {
        How::Worktree => {
            format!(" It works in its own worktree{on}. The project folder here stays as it is.")
        }
        How::Folder => format!(" It works in {folder}{on}."),
        How::New => format!(" The project was not here yet. It is in {folder} now{on}."),
    });
    if work.changes.is_some() {
        said.push_str(" The unsaved changes came along.");
    }
    if work.stays > 0 {
        said.push_str(&format!(
            " Files that Git ignores, such as .env, stayed on {from}."
        ));
    }
    if !work.own_git.is_empty() {
        said.push_str(&format!(
            " {} stayed on {from}, because it has its own Git history.",
            work.own_git.join(", ")
        ));
    }
    if work.lfs {
        said.push_str(" Run git lfs pull to get its large files.");
    }
    said
}
