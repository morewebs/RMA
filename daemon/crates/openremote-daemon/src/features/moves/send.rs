//! The end a chat leaves from: what goes along, the way there, and the mark it
//! gets once it goes on over there.

use std::collections::HashMap;
use std::future::Future;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use openremote_cloud::Mesh;
use openremote_core::{DeviceId, MovedTo, MovingTo, Session, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::arrive::{Answer, Ask, Landed};
use super::parcel::{self, Chat, Manifest, Picture, Work};
use super::repo::{self, Load, Source};
use super::{Job, OP, Ordering, Partly, Progress, Step, Trouble, WORKER, held, history};
use crate::app::App;
use crate::chat_git;

/// Parcels being sent, under the data folder.
pub(super) const LEAVING: &str = "departures";
/// A machine that says nothing for this long is not there.
const ANSWER: Duration = Duration::from_secs(60);
/// Laying out a large project takes a while.
const OPENING: Duration = Duration::from_secs(45 * 60);
/// How long a move waits for a machine that went away before all was sent.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// The same for a worker, whose lead waits for it.
const WORKER_PATIENCE: Duration = Duration::from_secs(2 * 60);
/// How often a machine that may have the chat already is asked.
const ASK_AGAIN: Duration = Duration::from_secs(10);
pub(super) const PIECE: usize = 64 * 1024;

/// What the console shows before anything moves.
#[derive(Serialize)]
pub(super) struct Seen {
    #[serde(flatten)]
    answer: Answer,
    /// None: the chat works in no folder.
    load: Option<Load>,
    /// Commits the machine does not have yet.
    commits: usize,
    /// Only this computer has the chat now. There, every device gets to see it.
    private: bool,
}

pub(super) fn mesh(app: &App) -> Result<Arc<Mesh>, Trouble> {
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

pub(super) fn header(op: &str, step: &str, chat: SessionId) -> Value {
    json!({"op": op, "step": step, "chat": chat})
}

/// What a machine says, or its refusal.
pub(super) fn said<T: for<'a> Deserialize<'a>>(value: Value) -> Result<T, Trouble> {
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
    put(app, machine, &header(OP, "look", session.id), &ask).await
}

/// Asks a machine something, and reads its answer.
pub(super) async fn put<T: for<'a> Deserialize<'a>>(
    app: &App,
    machine: DeviceId,
    header: &Value,
    ask: &impl Serialize,
) -> Result<T, Trouble> {
    let ask = serde_json::to_vec(ask).map_err(|e| Trouble::Failed(e.to_string()))?;
    let asked = async {
        let mut channel = mesh(app)?.open_channel(machine, header).await?;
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
        private: session.executor.is_none(),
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
    if let Some(job) = jobs.get(&id).filter(|job| !job.progress.ended()) {
        return Ok(job.progress.clone());
    }
    // One whose end is not known comes first.
    let left = app.supervisor.session(&id)?.moving_to;
    if let Some((device, chat)) = left.and_then(|to| Some((to.device, to.chat?))) {
        return Ok(go_after(app, &mut jobs, id, device, chat));
    }
    let owned = Arc::clone(app);
    let progress = Progress::new(machine, Step::Packing);
    Ok(begin(app, &mut jobs, id, progress, |turn| async move {
        run(&owned, &mesh, id, turn, machine).await
    }))
}

/// Puts a move among the others and lets it run to its end.
fn begin<F>(
    app: &Arc<App>,
    jobs: &mut HashMap<SessionId, Job>,
    id: SessionId,
    progress: Progress,
    work: impl FnOnce(u64) -> F,
) -> Progress
where
    F: Future<Output = Result<Landed, Trouble>> + Send + 'static,
{
    let turn = app.moves.turns.fetch_add(1, Ordering::Relaxed);
    let (owned, work) = (Arc::clone(app), work(turn));
    let task = tokio::spawn(async move {
        let moved = work.await;
        if let Err(why) = &moved {
            eprintln!("moving chat {id}: {why}");
        }
        let _ = owned.moves.with(&id, turn, |progress| {
            progress.unsure = false;
            match moved {
                Ok(landed) => {
                    progress.step = Step::Done;
                    progress.chat = Some(landed.chat);
                    progress.folder = landed.folder;
                }
                Err(why) => {
                    progress.step = Step::Failed;
                    progress.code = Some(why.code());
                    progress.error = Some(why.to_string());
                    owned.supervisor.on_its_way(&id, None)?;
                }
            }
            Ok(())
        });
    });
    // The task waits for the lock on its first word, so the job is there.
    let task = Some(task.abort_handle());
    let begun = progress.clone();
    let job = Job {
        progress,
        task,
        turn,
    };
    jobs.insert(id, job);
    begun
}

/// Finds out how a move ended that a restart cut short.
fn go_after(
    app: &Arc<App>,
    jobs: &mut HashMap<SessionId, Job>,
    id: SessionId,
    machine: DeviceId,
    chat: SessionId,
) -> Progress {
    let owned = Arc::clone(app);
    let progress = Progress::new(machine, Step::Opening);
    begin(app, jobs, id, progress, |turn| async move {
        // Nobody writes in it until that is known.
        let _still = owned.supervisor.hold_still(&id).await.ok();
        loop {
            match is_there(&owned, id, machine, chat).await {
                Ok(Some(landed)) => {
                    let place = moved_note(&owned, machine, &landed);
                    settle(&owned, id, turn, machine, &landed, place)?;
                    return Ok(landed);
                }
                Ok(None) => return Err(Trouble::CutShort),
                Err(_) => {}
            }
            owned.moves.with(&id, turn, |progress| {
                progress.unsure = true;
                Ok(())
            })?;
            tokio::time::sleep(ASK_AGAIN).await;
        }
    })
}

/// Whether the machine has the chat a move made there. It answers once it is
/// done with whatever it lays out.
async fn is_there(
    app: &App,
    id: SessionId,
    machine: DeviceId,
    chat: SessionId,
) -> Result<Option<Landed>, Trouble> {
    let mut header = header(OP, "there", id);
    header["as"] = json!(chat);
    let asked = async {
        let mut channel = mesh(app)?.open_channel(machine, &header).await?;
        Ok::<_, Trouble>(channel.receiver.head().await?.unwrap_or_default())
    };
    let answer = tokio::time::timeout(OPENING, asked)
        .await
        .map_err(|_| Trouble::Offline("that machine did not answer".into()))??;
    match answer.get("landed") {
        Some(Value::Null) => Ok(None),
        Some(landed) => said(landed.clone()).map(Some),
        None => said(answer).map(Some),
    }
}

/// Takes up the moves a restart cut short.
pub(super) async fn take_up(app: &Arc<App>) {
    // Whatever was packed then is packed anew.
    sweep(&app.data_dir.join(LEAVING), Duration::ZERO);
    for session in app.supervisor.sessions() {
        let Some(to) = session.moving_to else {
            continue;
        };
        if app.supervisor.is_ours(&session.id).is_err() {
            continue;
        }
        match to.chat {
            Some(chat) => {
                let mut jobs = held(&app.moves.jobs);
                if !jobs.contains_key(&session.id) {
                    go_after(app, &mut jobs, session.id, to.device, chat);
                }
            }
            None => {
                let _ = app.supervisor.on_its_way(&session.id, None);
            }
        }
    }
}

/// Tells a machine that the rest of a parcel does not come.
pub(super) fn never_mind(app: &Arc<App>, op: &'static str, id: SessionId, parcel: Partly) {
    let app = Arc::clone(app);
    tokio::spawn(async move {
        let mut header = header(op, "drop", id);
        header["as"] = json!(parcel.chat);
        if let Ok(mesh) = mesh(&app) {
            if let Ok(mut channel) = mesh.open_channel(parcel.machine, &header).await {
                let _ = tokio::time::timeout(ANSWER, channel.receiver.head()).await;
            }
        }
    });
}

/// A file that goes when the move ends, however it ends.
pub(super) struct Parcel(pub PathBuf);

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
    turn: u64,
    machine: DeviceId,
) -> Result<Landed, Trouble> {
    let still = app.supervisor.hold_still(&id).await?;
    let to = MovingTo {
        device: machine,
        chat: None,
    };
    app.moves.with(&id, turn, |_| {
        Ok(app.supervisor.on_its_way(&id, Some(to))?)
    })?;
    let session = app.supervisor.can_leave(&id)?;
    let source = survey(&session).await?;
    let answer = ask(app, machine, &session, source.as_ref()).await?;

    let events = app.supervisor.turn_events(&id);
    let dir = app.data_dir.join(LEAVING);
    openremote_core::fsx::create_private_dir(&dir)?;
    let parcel = Parcel(dir.join(format!("{id}-{turn}.parcel")));
    let from = my_name(mesh);
    let have = answer.lands.and_then(|lands| lands.have);
    let stays = source.as_ref().map_or(0, |s| s.load.stays_total);
    pack(app, &session, events, source, have, from, &parcel.0).await?;

    let path = parcel.0.clone();
    let (size, sha) = blocking(move || parcel::measure(&path)).await??;
    let chat = app.moves.chat_there(id, machine, &sha);
    app.moves.with(&id, turn, |progress| {
        progress.step = Step::Sending;
        progress.total = size;
        Ok(())
    })?;
    let trip = Trip {
        app,
        mesh,
        id,
        why: Why::Move(turn),
        chat,
        machine,
        size,
        sha,
    };
    let landed = trip.there(&parcel.0).await?;
    let mut note = moved_note(app, machine, &landed);
    if stays > 0 {
        note.push_str(" Files that Git ignores stayed here.");
    }
    settle(app, id, turn, machine, &landed, note)?;
    drop(still);
    Ok(landed)
}

/// This machine, as the account names it.
pub(super) fn my_name(mesh: &Mesh) -> String {
    let me = mesh.peer(mesh.me());
    me.map_or_else(|| "another machine".into(), |me| me.name)
}

fn moved_note(app: &App, machine: DeviceId, landed: &Landed) -> String {
    let peer = app.cloud.mesh().and_then(|mesh| mesh.peer(machine));
    let name = peer.map_or_else(|| "another machine".into(), |peer| peer.name);
    match &landed.folder {
        Some(folder) => format!("Moved to {name}, where it works in {}.", folder.display()),
        None => format!("Moved to {name}."),
    }
}

/// The chat is there, so the one here is to be read.
fn settle(
    app: &App,
    id: SessionId,
    turn: u64,
    machine: DeviceId,
    landed: &Landed,
    note: String,
) -> Result<(), Trouble> {
    let to = MovedTo {
        device: machine,
        chat: landed.chat,
    };
    app.moves
        .with(&id, turn, |_| Ok(app.supervisor.gone_to(&id, to, note)?))?;
    held(&app.moves.partly).remove(&id);
    Ok(())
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
                own_git: source.load.own_git,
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
            order: None,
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
    fits(path)
}

pub(super) fn fits(parcel: &Path) -> Result<(), Trouble> {
    if parcel.metadata()?.len() > super::arrive::MAX_PARCEL {
        return Err(Trouble::Failed(
            "This project is too large to move. Clone it on the other machine first.".into(),
        ));
    }
    Ok(())
}

/// What is on its way, and until when it can be called off.
pub(super) enum Why<'a> {
    /// The move of a chat with this turn.
    Move(u64),
    /// A worker, unless this says nobody wants it any more.
    Worker(&'a (dyn Fn() -> bool + Send + Sync)),
}

/// One parcel on its way.
pub(super) struct Trip<'a> {
    pub app: &'a App,
    pub mesh: &'a Arc<Mesh>,
    pub id: SessionId,
    pub why: Why<'a>,
    /// The chat it becomes there.
    pub chat: SessionId,
    pub machine: DeviceId,
    pub size: u64,
    pub sha: String,
}

/// How far a parcel came, over all its connections.
#[derive(Default)]
struct Way {
    sent: u64,
    /// All of it was sent once. From then on the chat may be there, whatever
    /// is heard of it.
    whole: bool,
}

/// What the other machine says of the chat it was sent. Anything unclear is
/// no answer, and asked for again.
fn verdict(value: Value) -> Result<Result<Landed, Trouble>, Trouble> {
    let clear = value["error"].is_string() || value["chat"].is_string();
    if clear {
        Ok(said(value))
    } else {
        Err(Trouble::Offline("it did not answer clearly".into()))
    }
}

impl Trip<'_> {
    /// Sends it, going on where it was after a lost connection.
    pub async fn there(&self, path: &Path) -> Result<Landed, Trouble> {
        let mut way = Way::default();
        let mut heard = Instant::now();
        let mut furthest = 0;
        // An agent waits for its worker, and nobody waits for a move.
        let worker = matches!(self.why, Why::Worker(_));
        let patience = if worker { WORKER_PATIENCE } else { PATIENCE };
        let mut unsure: Option<Instant> = None;
        loop {
            match self.once(path, &mut way).await {
                Ok(answer) => return answer,
                Err(why) if way.whole => {
                    eprintln!("sending chat {}: {why}; asking again", self.id);
                    if worker {
                        if unsure.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
                            return Err(Trouble::Offline(format!(
                                "{why}. The worker may have started there; its chat shows up here once that machine is back"
                            )));
                        }
                    } else {
                        self.at(|progress| progress.unsure = true)?;
                    }
                    tokio::time::sleep(ASK_AGAIN).await;
                    continue;
                }
                Err(Trouble::Offline(why)) => {
                    if way.sent > furthest {
                        furthest = way.sent;
                        heard = Instant::now();
                    }
                    if heard.elapsed() > patience {
                        return Err(Trouble::Offline(why));
                    }
                }
                Err(why) => return Err(why),
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    fn at(&self, change: impl FnOnce(&mut Progress)) -> Result<(), Trouble> {
        match &self.why {
            Why::Move(turn) => self.app.moves.with(&self.id, *turn, |progress| {
                change(progress);
                Ok(())
            }),
            Why::Worker(called_off) if called_off() => {
                Err(Trouble::NotNow("The start was called off.".into()))
            }
            Why::Worker(_) => Ok(()),
        }
    }

    /// Nothing is called off from here on: the chat may be there any moment.
    fn all_sent(&self) -> Result<(), Trouble> {
        let Why::Move(turn) = &self.why else {
            return self.at(|_| {});
        };
        self.app.moves.with(&self.id, *turn, |progress| {
            let to = MovingTo {
                device: self.machine,
                chat: Some(self.chat),
            };
            self.app.supervisor.on_its_way(&self.id, Some(to))?;
            progress.step = Step::Opening;
            Ok(())
        })
    }

    /// One connection's worth. The outer error is a way that broke off, the
    /// inner one what the machine says.
    async fn once(&self, path: &Path, way: &mut Way) -> Result<Result<Landed, Trouble>, Trouble> {
        let op = match self.why {
            Why::Move(_) => OP,
            Why::Worker(_) => WORKER,
        };
        let mut header = header(op, "send", self.id);
        header["as"] = json!(self.chat);
        header["size"] = json!(self.size);
        header["sha"] = json!(self.sha);
        let mut channel = self.mesh.open_channel(self.machine, &header).await?;
        // It may be laying out this same chat, from before the link dropped.
        let head = tokio::time::timeout(OPENING, channel.receiver.head())
            .await
            .map_err(|_| Trouble::Offline("that machine did not answer".into()))??
            .unwrap_or_default();
        // One that may be there already is found out about, wanted or not.
        if !way.whole {
            self.at(|progress| progress.unsure = false)?;
        }
        if head["landed"].is_object() {
            return verdict(head["landed"].clone());
        }
        let Some(at) = head["at"].as_u64().filter(|at| *at <= self.size) else {
            return verdict(head);
        };
        channel.sender.bulk();
        let mut file = tokio::fs::File::open(path).await?;
        file.seek(SeekFrom::Start(at)).await?;
        way.sent = at;
        self.at(|progress| progress.sent = at)?;
        let mut piece = vec![0; PIECE];
        while way.sent < self.size {
            let count = file.read(&mut piece).await?;
            if count == 0 {
                return Err(Trouble::Failed("the parcel changed on its way".into()));
            }
            if let Err(gone) = channel.sender.send(&piece[..count]).await {
                // Its own reason, when it had one to stop.
                let mut why = Vec::new();
                while let Some(bytes) = channel.receiver.receive().await? {
                    why.extend(bytes);
                }
                return match serde_json::from_slice(&why) {
                    Ok(why) => verdict(why),
                    Err(_) => Err(gone.into()),
                };
            }
            way.sent += count as u64;
            self.at(|progress| progress.sent = way.sent)?;
        }
        self.all_sent()?;
        way.whole = true;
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
            .map_err(|_| Trouble::Offline("that machine did not finish".into()))??;
        verdict(serde_json::from_slice(&answer).unwrap_or_default())
    }
}
