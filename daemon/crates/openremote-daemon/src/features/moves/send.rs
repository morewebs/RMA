//! The end a chat leaves from: what goes along, the way there, and the mark it
//! gets once it goes on over there.

use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use openremote_cloud::Mesh;
use openremote_core::{DeviceId, MovedTo, Session, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::arrive::{Answer, Ask, Landed};
use super::parcel::{self, Chat, Manifest, Picture, Work};
use super::repo::{self, Load, Source};
use super::{Job, OP, Progress, Step, Trouble, held, history};
use crate::app::App;
use crate::chat_git;

/// Parcels being sent, under the data folder.
const LEAVING: &str = "departures";
/// A machine that says nothing for this long is not there.
const ANSWER: Duration = Duration::from_secs(60);
/// Laying out a large project takes a while.
const OPENING: Duration = Duration::from_secs(45 * 60);
/// How long a move waits for a machine that went away.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
const PIECE: usize = 64 * 1024;

/// What the console shows before anything moves.
#[derive(Serialize)]
pub(super) struct Seen {
    #[serde(flatten)]
    answer: Answer,
    /// None: the chat works in no folder.
    load: Option<Load>,
    /// Commits the machine does not have yet.
    commits: usize,
}

fn mesh(app: &App) -> Result<Arc<Mesh>, Trouble> {
    app.cloud.mesh().ok_or_else(|| {
        Trouble::Offline("this computer is not connected to your other machines".into())
    })
}

async fn survey(session: &Session) -> Result<Option<Source>, Trouble> {
    match &session.workspace {
        Some(folder) => repo::survey(folder).await.map(Some),
        None => Ok(None),
    }
}

fn header(step: &str, chat: SessionId) -> Value {
    json!({"op": OP, "step": step, "chat": chat})
}

/// What a machine says, or its refusal.
fn said<T: for<'a> Deserialize<'a>>(value: Value) -> Result<T, Trouble> {
    if let Some(why) = value["error"].as_str() {
        return Err(match value["code"].as_str() {
            Some("no-app") => Trouble::NoApp(why.into()),
            Some("refused") => Trouble::Refused(why.into()),
            _ => Trouble::Failed(why.into()),
        });
    }
    serde_json::from_value(value).map_err(|_| Trouble::Failed("it did not answer clearly".into()))
}

async fn ask(
    app: &App,
    machine: DeviceId,
    session: &Session,
    source: Option<&Source>,
) -> Result<Answer, Trouble> {
    let apps = app.supervisor.harnesses();
    let name = apps.into_iter().find(|a| a.id == session.harness);
    let ask = Ask {
        app: session.harness.clone(),
        app_name: name.map_or_else(|| session.harness.clone(), |app| app.name),
        repo: source.map(|source| source.repo.clone()),
        trail: source.map(|s| s.trail.clone()).unwrap_or_default(),
    };
    let ask = serde_json::to_vec(&ask).map_err(|e| Trouble::Failed(e.to_string()))?;
    let asked = async {
        let mesh = mesh(app)?;
        let mut channel = mesh
            .open_channel(machine, &header("look", session.id))
            .await?;
        // A machine that refuses hangs up, and says why in its answer.
        let _ = channel.sender.send(&ask).await;
        let _ = channel.sender.end();
        said(channel.receiver.head().await?.unwrap_or_default())
    };
    tokio::time::timeout(ANSWER, asked)
        .await
        .unwrap_or_else(|_| Err(Trouble::Offline("that machine did not answer".into())))
}

pub(super) async fn look(app: &App, id: SessionId, machine: DeviceId) -> Result<Seen, Trouble> {
    let session = app.supervisor.can_leave(&id)?;
    let source = survey(&session).await?;
    let answer = ask(app, machine, &session, source.as_ref()).await?;
    let have = answer.lands.as_ref().and_then(|l| l.have.as_deref());
    let commits = match &source {
        Some(source) => repo::commits(&source.top, have).await,
        None => 0,
    };
    Ok(Seen {
        answer,
        load: source.map(|source| source.load),
        commits,
    })
}

/// Begins a move, or answers with the one under way.
pub(super) fn start(app: &Arc<App>, id: SessionId, machine: DeviceId) -> Result<Progress, Trouble> {
    let mesh = mesh(app)?;
    if machine == mesh.me() {
        return Err(Trouble::NotNow(
            "The chat is on that machine already.".into(),
        ));
    }
    let mut jobs = held(&app.moves.jobs);
    if let Some(job) = jobs.get(&id) {
        if !matches!(job.progress.step, Step::Done | Step::Failed) {
            return Ok(job.progress.clone());
        }
    }
    let progress = Progress {
        machine,
        step: Step::Packing,
        sent: 0,
        total: 0,
        chat: None,
        folder: None,
        error: None,
        code: None,
    };
    let owned = Arc::clone(app);
    let task = tokio::spawn(async move {
        let moved = run(&owned, &mesh, id, machine).await;
        if let Err(why) = &moved {
            eprintln!("moving chat {id}: {why}");
        }
        owned.moves.update(&id, |progress| match moved {
            Ok(landed) => {
                progress.step = Step::Done;
                progress.chat = Some(landed.chat);
                progress.folder = landed.folder;
            }
            Err(why) => {
                progress.step = Step::Failed;
                progress.code = Some(why.code());
                progress.error = Some(why.to_string());
            }
        });
    });
    // The task waits for the lock on its first word, so the job is there.
    let task = Some(task.abort_handle());
    let begun = progress.clone();
    jobs.insert(id, Job { progress, task });
    Ok(begun)
}

/// A file that goes when the move ends, however it ends.
struct Parcel(PathBuf);

impl Drop for Parcel {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Files here that no move will come back for.
pub(super) fn sweep(dir: &Path, older: Duration) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let age = entry.metadata().and_then(|m| m.modified()).ok();
        if age
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > older)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

async fn run(
    app: &Arc<App>,
    mesh: &Arc<Mesh>,
    id: SessionId,
    machine: DeviceId,
) -> Result<Landed, Trouble> {
    let still = app.supervisor.hold_still(&id).await?;
    let session = app.supervisor.can_leave(&id)?;
    let source = survey(&session).await?;
    let answer = ask(app, machine, &session, source.as_ref()).await?;

    let events = app.supervisor.turn_events(&id);
    let at = app.supervisor.with_store(|store| store.next_seq(&id));
    let chat = app.moves.chat_there(id, machine, at);
    let dir = app.data_dir.join(LEAVING);
    openremote_core::fsx::create_private_dir(&dir)?;
    sweep(&dir, Duration::from_secs(24 * 60 * 60));
    let parcel = Parcel(dir.join(format!("{chat}.parcel")));
    let from = mesh.peer(mesh.me()).map(|me| me.name);
    let from = from.unwrap_or_else(|| "another machine".into());
    let have = answer.lands.and_then(|lands| lands.have);
    let stays = source.as_ref().map_or(0, |s| s.load.stays_total);
    pack(app, &session, events, source, have, from, &parcel.0).await?;

    let path = parcel.0.clone();
    let (size, sha) = blocking(move || parcel::measure(&path)).await??;
    app.moves.update(&id, |progress| {
        progress.step = Step::Sending;
        progress.total = size;
    });
    let trip = Trip {
        app,
        mesh,
        id,
        chat,
        machine,
        size,
        sha,
    };
    let landed = trip.there(&parcel.0).await?;

    let name = mesh.peer(machine).map(|peer| peer.name);
    let name = name.unwrap_or_else(|| "another machine".into());
    let place = match &landed.folder {
        Some(folder) => format!(", where it works in {}", folder.display()),
        None => String::new(),
    };
    let left = if stays > 0 {
        " Files that Git ignores stayed here."
    } else {
        ""
    };
    let note = format!("Moved to {name}{place}.{left}");
    let to = MovedTo {
        device: machine,
        chat: landed.chat,
    };
    app.supervisor.gone_to(&id, to, note)?;
    app.moves.heard(&id);
    drop(still);
    Ok(landed)
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Trouble> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Trouble::Failed(e.to_string()))
}

/// Writes everything that goes along to `path`.
async fn pack(
    app: &Arc<App>,
    session: &Session,
    events: Vec<openremote_core::Event>,
    source: Option<Source>,
    have: Option<String>,
    from: String,
    path: &Path,
) -> Result<(), Trouble> {
    let mut top = None;
    let work = match source {
        Some(source) => {
            let head = source.repo.head.clone();
            let changes = repo::changes(&app.data_dir, &source.top, &head).await?;
            let own = chat_git::record(&app.data_dir, &session.id);
            let work = Work {
                packed: changes.is_some() || have.as_deref() != Some(&head),
                changes,
                have,
                base_sha: own.as_ref().map(|own| own.base_sha.clone()),
                base_branch: own.and_then(|own| own.base_branch),
                lfs: source.load.lfs,
                stays: source.load.stays_total,
                repo: source.repo,
            };
            top = Some(source.top);
            Some(work)
        }
        None => None,
    };
    let chat = Chat {
        id: session.id,
        harness: session.harness.clone(),
        model: session.model.clone(),
        effort: session.effort.clone(),
        permission_mode: session.permission_mode.clone(),
        fast: session.fast,
        title: session.title.clone(),
        title_source: session.title_source,
        created_at: session.created_at,
        last_prompt_at: session.last_prompt_at,
        next_turn: session.next_turn,
    };
    let blobs = app.supervisor.blobs();
    let (to, for_git) = (path.to_path_buf(), work.clone());
    blocking(move || {
        let events = history::of(events);
        let mut pictures = Vec::new();
        for (sha, mime) in history::blobs(&events) {
            // One that is gone here is gone there too.
            if let Some((_, _, size)) = blobs.get_part(&sha, 0, 0).ok().flatten() {
                pictures.push(Picture { sha, mime, size });
            }
        }
        let mut manifest = Manifest {
            chat,
            from,
            work,
            history: 0,
            pictures,
        };
        parcel::write(&to, &mut manifest, &events, |sha| {
            Ok(blobs.get(sha)?.map(|(_, bytes)| bytes))
        })
    })
    .await??;
    if let (Some(top), Some(work)) = (top, for_git.filter(|work| work.packed)) {
        let end = std::fs::OpenOptions::new().append(true).open(path)?;
        repo::pack(&top, &work, end).await?;
    }
    if path.metadata()?.len() > super::arrive::MAX_PARCEL {
        return Err(Trouble::Failed(
            "This project is too large to move. Clone it on the other machine first.".into(),
        ));
    }
    Ok(())
}

/// One parcel on its way.
struct Trip<'a> {
    app: &'a App,
    mesh: &'a Arc<Mesh>,
    id: SessionId,
    chat: SessionId,
    machine: DeviceId,
    size: u64,
    sha: String,
}

impl Trip<'_> {
    /// Sends it, going on where it was after a lost connection.
    async fn there(&self, path: &Path) -> Result<Landed, Trouble> {
        let mut heard = Instant::now();
        let mut furthest = 0;
        loop {
            let mut sent = 0;
            let why = match self.once(path, &mut sent).await {
                Err(Trouble::Offline(why)) => why,
                ended => return ended,
            };
            if sent > furthest {
                furthest = sent;
                heard = Instant::now();
            }
            if heard.elapsed() > PATIENCE {
                return Err(Trouble::Offline(why));
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    fn at(&self, step: Step, sent: u64) {
        self.app.moves.update(&self.id, |progress| {
            progress.step = step;
            progress.sent = sent;
        });
    }

    async fn once(&self, path: &Path, sent: &mut u64) -> Result<Landed, Trouble> {
        let mut header = header("send", self.id);
        header["as"] = json!(self.chat);
        header["size"] = json!(self.size);
        header["sha"] = json!(self.sha);
        let mut channel = self.mesh.open_channel(self.machine, &header).await?;
        // It may be laying out this same chat, from before the link dropped.
        let head = tokio::time::timeout(OPENING, channel.receiver.head())
            .await
            .map_err(|_| Trouble::Offline("that machine did not answer".into()))??
            .unwrap_or_default();
        if head["landed"].is_object() {
            return said(head["landed"].clone());
        }
        let Some(at) = head["at"].as_u64().filter(|at| *at <= self.size) else {
            return said(head);
        };
        channel.sender.bulk();
        let mut file = tokio::fs::File::open(path).await?;
        file.seek(SeekFrom::Start(at)).await?;
        *sent = at;
        self.at(Step::Sending, at);
        let mut piece = vec![0; PIECE];
        while *sent < self.size {
            let count = file.read(&mut piece).await?;
            if count == 0 {
                return Err(Trouble::Failed("the parcel changed on its way".into()));
            }
            if let Err(gone) = channel.sender.send(&piece[..count]).await {
                // Its own reason, when it had one to stop.
                while channel.receiver.receive().await?.is_some() {}
                return Err(gone.into());
            }
            *sent += count as u64;
            self.at(Step::Sending, *sent);
        }
        // Nothing is called off from here on: it may be there already.
        self.at(Step::Opening, *sent);
        channel.sender.end()?;
        let mut answer = Vec::new();
        let all = async {
            while let Some(bytes) = channel.receiver.receive().await? {
                answer.extend(bytes);
            }
            Ok::<_, Trouble>(())
        };
        tokio::time::timeout(OPENING, all)
            .await
            .map_err(|_| Trouble::Failed("that machine did not finish".into()))??;
        said(serde_json::from_slice(&answer).unwrap_or_default())
    }
}
