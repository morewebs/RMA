//! Going on with another App's chat: whether it is open elsewhere, its
//! history as RMA's own events, and which RMA chat goes on with which log.
use super::convert::{Converter, Picture, Step, written_at};
use super::holder::{self, Holder};
use super::provider::{
    AppKind, Entry, LogFile, RMA_IN_CLAUDE, RUNNING_FOR, Source, local_path, open_source_file,
    turn_open, unpack,
};
use super::{MAX_HISTORY_LINE, MAX_LINE, MAX_LOG_BYTES, NativeChats, ReadError, tail};
use crate::images::{MAX_TOOL_IMAGE_BYTES, sha256_hex, sniff};
use base64::Engine;
use openremote_core::{
    ChatMessage, EventPayload, ImageRef, MessageRole, Session, SessionId, TurnOutcome,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A turn that wrote this lately is being written now.
const WRITING: Duration = Duration::from_secs(20);
const READ_AT_ONCE: usize = 512;
/// Step numbers left for each byte of a log: a record has fewer steps than
/// this, and the numbers stay exact in the console.
const STEPS: u64 = 1024;
/// RMA reads a log before each of its turns, so what it has to know again are
/// the turns since then: rarely more than one.
const OWN_TURNS: usize = 64;
/// How far back the newest record that names its turn or program is looked for.
const NAMED_PAGES: usize = 8;
const NAMED_PAGE: usize = 256;

/// The log an RMA chat goes on with.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Link {
    source_id: String,
    pub native_id: String,
    path: PathBuf,
    /// Everything before this is in the RMA chat.
    offset: u64,
    /// The RMA chat's own events up to here were weighed against the log.
    #[serde(default)]
    seen: u64,
    /// The chat started as a copy, and never writes this log.
    #[serde(default)]
    copy: bool,
    /// The App's names for RMA's own latest turns, where it has any (Codex).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    own_turns: Vec<String>,
}

pub(super) type Links = BTreeMap<SessionId, Link>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Open {
    No,
    Elsewhere,
    /// Its last turn never ended, and nothing says who has it.
    Unknown,
}

#[derive(Debug, Serialize)]
pub(crate) struct Standing {
    pub open: Open,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub busy: bool,
    archived: bool,
    conflict: bool,
    /// The folder the chat works in is still there.
    folder: bool,
}

/// What the evidence comes to.
fn standing(
    held: std::io::Result<Option<Holder>>,
    turn_is_open: bool,
    written: Option<Duration>,
) -> (Open, Option<String>, bool) {
    let writing = turn_is_open && written.is_some_and(|ago| ago < WRITING);
    match held {
        Ok(Some(holder)) => (
            Open::Elsewhere,
            Some(holder.place),
            holder.busy.unwrap_or(turn_is_open),
        ),
        _ if writing => (Open::Elsewhere, None, true),
        Err(_) => (Open::Unknown, None, false),
        Ok(None) if turn_is_open => (Open::Unknown, None, false),
        Ok(None) => (Open::No, None, false),
    }
}

fn look(
    app: AppKind,
    home: &Path,
    native_id: &str,
    log: Option<&Path>,
) -> std::io::Result<Option<Holder>> {
    let me = std::process::id();
    match app {
        AppKind::Claude => {
            if !holder::claude_lists(home, native_id) {
                return Ok(None);
            }
            holder::claude(home, native_id, &holder::processes()?, me, holder::started)
        }
        AppKind::Codex => {
            let pids = holder::having_open(&holder::codex_files(home, native_id, log))?;
            if pids.iter().all(|pid| *pid == me) {
                return Ok(None);
            }
            Ok(holder::codex(&pids, &holder::processes()?, me))
        }
    }
}

/// Numbers the turns of steps read in order.
struct Writer {
    turn: u64,
    open: bool,
    names: BTreeMap<String, String>,
}

impl Writer {
    fn new(next_turn: u64) -> Self {
        Self {
            turn: next_turn,
            open: false,
            names: BTreeMap::new(),
        }
    }

    /// The turn the next step belongs to, once one has begun.
    fn current(&self) -> u64 {
        if self.open {
            self.turn
        } else {
            self.turn.saturating_sub(1)
        }
    }

    fn write(
        &mut self,
        step: Step,
        id: String,
        keep: &mut impl FnMut(&Picture) -> Option<ImageRef>,
    ) -> Vec<EventPayload> {
        let mut out = Vec::new();
        if matches!(step, Step::Ended(_)) && !self.open {
            return out;
        }
        if matches!(step, Step::User { .. }) && !self.open {
            self.open = true;
            out.push(EventPayload::TurnStarted { turn: self.turn });
        }
        if let Step::Started { call, name, .. } = &step {
            self.names.insert(call.clone(), name.clone());
        }
        let ended = matches!(step, Step::Ended(_));
        out.extend(payloads(step, self.current(), id, &self.names, keep));
        if ended {
            self.open = false;
            self.turn += 1;
        }
        out
    }

    /// A log that stops in the middle of a turn: nothing goes on with it.
    fn close(&mut self) -> Option<EventPayload> {
        if !self.open {
            return None;
        }
        let turn = self.turn;
        self.open = false;
        self.turn += 1;
        Some(ended(turn, TurnOutcome::Interrupted))
    }
}

fn ended(turn: u64, coarse: TurnOutcome) -> EventPayload {
    EventPayload::TurnCompleted {
        turn,
        outcome: match coarse {
            TurnOutcome::Completed => "completed",
            TurnOutcome::Interrupted => "interrupted",
            TurnOutcome::Failed => "failed",
        }
        .into(),
        coarse,
    }
}

fn payloads(
    step: Step,
    turn: u64,
    id: String,
    names: &BTreeMap<String, String>,
    keep: &mut impl FnMut(&Picture) -> Option<ImageRef>,
) -> Vec<EventPayload> {
    let mut lost = 0;
    let mut kept = |images: &[Picture]| -> Vec<ImageRef> {
        let found: Vec<_> = images.iter().filter_map(&mut *keep).collect();
        lost = images.len() - found.len();
        found
    };
    let said = |role, text, images| EventPayload::MessageAdded {
        message: ChatMessage {
            id,
            turn,
            role,
            text,
            origin: None,
            by: None,
            images,
            media: Vec::new(),
        },
    };
    let mut out = vec![match step {
        Step::User { text, images } => said(MessageRole::User, text, kept(&images)),
        Step::Assistant { text } => said(MessageRole::Assistant, text, Vec::new()),
        Step::Started { call, name, input } => EventPayload::ToolStarted {
            turn,
            name,
            input,
            call_id: Some(call),
            parent_call_id: None,
        },
        Step::Finished {
            call,
            name,
            output,
            is_error,
            images,
        } => EventPayload::ToolResult {
            turn,
            name: name
                .or_else(|| names.get(&call).cloned())
                .unwrap_or_default(),
            output: output.into(),
            is_error,
            images: kept(&images),
            shown: Vec::new(),
            call_id: Some(call),
            parent_call_id: None,
        },
        Step::Note(text) => EventPayload::NoteAdded { text },
        Step::Ended(coarse) => ended(turn, coarse),
    }];
    if lost > 0 {
        out.push(EventPayload::NoteAdded {
            text: "A picture here is no longer on this computer.".into(),
        });
    }
    out
}

/// A picture's bytes, if they still are one.
fn bytes_of(picture: &Picture) -> Option<(&'static str, Vec<u8>)> {
    let bytes = match picture {
        Picture::Data(data) => base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .ok()?,
        Picture::File(path) => {
            if !path.is_absolute() || !local_path(path) {
                return None;
            }
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(MAX_TOOL_IMAGE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            bytes
        }
    };
    (bytes.len() <= MAX_TOOL_IMAGE_BYTES).then_some(())?;
    Some((sniff(&bytes)?, bytes))
}

pub(crate) type Dated = (Option<i64>, EventPayload);

/// A log's history, ready to become an RMA chat's.
pub(crate) struct Continued {
    pub app: &'static str,
    pub account: Option<String>,
    pub title: String,
    /// The title is the App's own, not the start of the first message.
    pub titled: bool,
    pub workspace: PathBuf,
    pub native_id: String,
    pub created_at: Option<u64>,
    pub updated_at: u64,
    pub events: Vec<Dated>,
    pub next_turn: u64,
    link: Link,
}

/// Where a log's reading stopped, to keep once the chat has the events.
pub(crate) struct CaughtUp {
    pub events: Vec<Dated>,
    pub next_turn: u64,
    offset: u64,
    path: PathBuf,
}

/// Whether what was read up to `offset` can still be what the log says there.
fn fits(file: &mut LogFile, offset: u64) -> bool {
    file.seek(SeekFrom::End(0)).is_ok_and(|len| len >= offset)
        && tail::starts_at(file, offset).is_ok_and(|starts| starts)
}

/// Whether the newest record that says so is of a turn RMA ran. None where
/// none does.
fn newest_is_own(app: AppKind, file: &mut LogFile, own_turns: &[String]) -> Option<bool> {
    let mut before = None;
    for _ in 0..NAMED_PAGES {
        let page = tail::latest(file, before, NAMED_PAGE, MAX_LINE).ok()?;
        let mut newest_first = page.records.iter().rev().filter_map(|r| r.value.as_ref());
        let own = newest_first.find_map(|record| match app {
            AppKind::Claude => Some(record["entrypoint"].as_str()? == RMA_IN_CLAUDE),
            AppKind::Codex => {
                let turn = record["payload"]["turn_id"].as_str()?;
                Some(own_turns.iter().any(|own| own == turn))
            }
        });
        if own.is_some() {
            return own;
        }
        before = Some(page.before?);
    }
    None
}

/// Whether the log's last turn is under way and not one RMA ran.
fn foreign_turn_is_open(app: AppKind, file: &mut LogFile, own_turns: &[String]) -> bool {
    last_turn_is_open(app, file)
        && !newest_is_own(app, file, own_turns).unwrap_or(!own_turns.is_empty())
}

fn last_turn_is_open(app: AppKind, file: &mut LogFile) -> bool {
    tail::latest(file, None, 64, MAX_LINE).is_ok_and(|page| {
        let records = page.records.iter().filter_map(|r| r.value.as_ref());
        turn_open(app, records) == Some(true)
    })
}

pub(super) fn converter(app: AppKind, file: &mut LogFile) -> std::io::Result<Converter> {
    let first = tail::after(file, 0, 1, MAX_HISTORY_LINE)?.records;
    let first = first.first().and_then(|record| record.value.as_ref());
    Ok(Converter::new(app, first))
}

/// The events of a page, as the console folds them. It numbers the turns:
/// a page does not know how many came before it.
pub(super) fn page_events(
    app: AppKind,
    file: &mut LogFile,
    records: &[tail::Record],
) -> std::io::Result<Vec<serde_json::Value>> {
    let mut converter = converter(app, file)?;
    let mut names = BTreeMap::new();
    let mut out = Vec::new();
    for record in records {
        let at = record.value.as_ref().and_then(written_at);
        let mut shown = 0;
        let mut name_picture = |_: &Picture| {
            shown += 1;
            Some(ImageRef {
                blob: format!("native-{}-{}", record.offset, shown - 1),
                mime: "image/png".into(),
            })
        };
        let mut i = 0;
        for step in converter.steps(record.value.as_ref()) {
            if let Step::Started { call, name, .. } = &step {
                names.insert(call.clone(), name.clone());
            }
            let id = format!("native-{}-{i}", record.offset);
            for payload in payloads(step, 0, id, &names, &mut name_picture) {
                let Ok(mut event) = serde_json::to_value(payload) else {
                    continue;
                };
                event["seq"] = (record.offset * STEPS + i.min(STEPS - 1)).into();
                if let Some(at) = at {
                    event["at"] = at.into();
                }
                out.push(event);
                i += 1;
            }
        }
    }
    Ok(out)
}

impl NativeChats {
    fn links(&self) -> std::sync::MutexGuard<'_, Links> {
        self.links.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn save_links(&self, links: &Links) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(links)?;
        openremote_core::fsx::write_private(&self.links_path, &bytes)
    }

    /// The App names a turn RMA begins, so RMA knows it again in the log.
    pub fn own_turn(&self, id: &SessionId, turn: String) {
        let mut links = self.links();
        let Some(link) = links.get_mut(id).filter(|link| !link.copy) else {
            return;
        };
        if link.own_turns.contains(&turn) {
            return;
        }
        link.own_turns.push(turn);
        let old = link.own_turns.len().saturating_sub(OWN_TURNS);
        link.own_turns.drain(..old);
        if let Err(err) = self.save_links(&links) {
            eprintln!("session {id}: the name of its turn wasn't kept: {err}");
        }
    }

    /// The first time since the start that this chat is in doubt.
    pub fn first_doubt(&self, id: SessionId) -> bool {
        let mut doubted = self.doubted.lock().unwrap_or_else(|err| err.into_inner());
        doubted.insert(id)
    }

    /// The log a chat goes on with, where it is now: its App moves logs,
    /// renames them and packs them. One that no longer has what was read of
    /// it comes only when there is no other.
    fn current_log(
        &self,
        app: AppKind,
        session: &Session,
        link: &Link,
        home: Option<&Path>,
    ) -> Option<(PathBuf, LogFile)> {
        let sources: Vec<Source> = home
            .map(|home| Source::new(app, home.to_path_buf(), None))
            .into_iter()
            .chain(self.sources.get(&link.source_id).cloned())
            .collect();
        let plain = |path: &Path| path.extension().is_some_and(|kind| kind == "jsonl");
        // Claude Code reads the log filed under the folder it works in.
        let folder = session
            .workspace
            .as_ref()
            .filter(|_| app == AppKind::Claude)
            .map(|cwd| openremote_claude::conversations::folder_key(&cwd.to_string_lossy()));
        let filed = |path: &Path| {
            folder.as_ref().is_none_or(|folder| {
                path.parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name.eq_ignore_ascii_case(folder))
            })
        };
        if plain(&link.path) && filed(&link.path) {
            for source in &sources {
                if let Ok(file) = open_source_file(&source.root, &link.path) {
                    let mut file = LogFile::Plain(file);
                    if fits(&mut file, link.offset) {
                        return Some((link.path.clone(), file));
                    }
                }
            }
        }
        let mut found = Vec::new();
        for source in &sources {
            for (path, written) in source.find(&link.native_id) {
                found.push((&source.root, path, written));
            }
        }
        found.sort_by_key(|(_, path, written)| {
            std::cmp::Reverse((filed(path), plain(path), *written))
        });
        let mut other = None;
        for (root, path, _) in found {
            let Ok(file) = open_source_file(root, &path) else {
                continue;
            };
            let mut file = if plain(&path) {
                LogFile::Plain(file)
            } else {
                match unpack(file, MAX_LOG_BYTES) {
                    Ok(bytes) if (bytes.len() as u64) < MAX_LOG_BYTES => {
                        LogFile::Packed(std::io::Cursor::new(bytes.into()))
                    }
                    _ => continue,
                }
            };
            if fits(&mut file, link.offset) {
                return Some((path, file));
            }
            other.get_or_insert((path, file));
        }
        other
    }

    /// The chat is a copy whose App has not made it yet: it still names the
    /// log it is a copy of.
    pub fn copy_pending(&self, session: &Session) -> bool {
        self.links().get(&session.id).is_some_and(|link| {
            link.copy && session.harness_session_ref.as_deref() == Some(&link.native_id)
        })
    }

    pub(super) fn entry_of(&self, id: &str) -> Result<Entry, ReadError> {
        let state = self.state();
        state.entries.get(id).cloned().ok_or(ReadError::NotFound)
    }

    fn turn_is_open(&self, entry: &Entry) -> bool {
        self.open_log(entry)
            .is_ok_and(|mut file| last_turn_is_open(entry.app, &mut file))
    }

    pub fn standing(&self, id: &str) -> Result<Standing, ReadError> {
        let entry = self.entry_of(id)?;
        let source = self
            .sources
            .get(&entry.source_id)
            .ok_or(ReadError::NotFound)?;
        let held = look(entry.app, &source.root, &entry.native_id, Some(&entry.path));
        let written = std::fs::metadata(&entry.path)
            .and_then(|metadata| metadata.modified())
            .ok()
            // A clock that went back still means it was written just now.
            .map(|at| at.elapsed().unwrap_or_default());
        // A turn left open long ago is history, whatever it says.
        let turn_is_open = !entry.packed
            && written.is_some_and(|ago| ago < RUNNING_FOR)
            && self.turn_is_open(&entry);
        let (open, place, busy) = standing(held, turn_is_open, written);
        Ok(Standing {
            open,
            place,
            busy,
            archived: entry.archived,
            conflict: entry.conflict,
            folder: entry
                .cwd
                .as_deref()
                .is_some_and(|cwd| Path::new(cwd).is_dir()),
        })
    }

    /// Whether an RMA chat's own conversation is open outside this RMA, and
    /// where, asked while RMA has no turn of its own under way. `home` is the
    /// App's folder for its account.
    pub fn held_elsewhere(
        &self,
        session: &Session,
        home: Option<PathBuf>,
    ) -> (Open, Option<String>) {
        self.holder_of(session, home).unwrap_or((Open::No, None))
    }

    /// None for a chat no other program can have.
    fn holder_of(
        &self,
        session: &Session,
        home: Option<PathBuf>,
    ) -> Option<(Open, Option<String>)> {
        let app = AppKind::of(&session.harness)?;
        let native_id = session.harness_session_ref.as_deref()?;
        if self.copy_pending(session) {
            return None;
        }
        let home = home.or_else(|| {
            let mut own = self.sources.values();
            own.find(|source| source.app == app && source.account.is_none())
                .map(|source| source.root.clone())
        })?;
        // The log says more only of a chat that began in the App: RMA knows
        // which of its turns are RMA's own.
        let link = self.links().get(&session.id).cloned();
        let link = link.filter(|link| !link.copy && link.native_id == native_id);
        let mut log = link
            .as_ref()
            .and_then(|link| self.current_log(app, session, link, Some(&home)));
        let path = log.as_ref().map(|(path, _)| path.clone());
        let held = look(app, &home, native_id, path.as_deref());
        let written = match &log {
            Some((_, LogFile::Plain(file))) => file
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok()
                .map(|at| at.elapsed().unwrap_or_default()),
            _ => None,
        };
        let turn_is_open = written.is_some_and(|ago| ago < RUNNING_FOR)
            && link
                .zip(log.as_mut())
                .is_some_and(|(link, (_, file))| foreign_turn_is_open(app, file, &link.own_turns));
        let (open, place, _) = standing(held, turn_is_open, written);
        Some((open, place))
    }

    pub fn picture(
        &self,
        id: &str,
        offset: u64,
        number: usize,
    ) -> Result<(&'static str, Vec<u8>), ReadError> {
        let entry = self.entry_of(id)?;
        if entry.conflict {
            return Err(ReadError::Changed);
        }
        let mut file = self.open_log(&entry)?;
        let unreadable = |_| ReadError::Unavailable;
        let mut converter = converter(entry.app, &mut file).map_err(unreadable)?;
        let record = tail::after(&mut file, offset, 1, MAX_HISTORY_LINE)
            .map_err(unreadable)?
            .records
            .pop()
            .and_then(|record| record.value)
            .ok_or(ReadError::NotFound)?;
        converter
            .steps(Some(&record))
            .into_iter()
            .flat_map(|step| match step {
                Step::User { images, .. } | Step::Finished { images, .. } => images,
                _ => Vec::new(),
            })
            .nth(number)
            .and_then(|picture| bytes_of(&picture))
            .ok_or(ReadError::NotFound)
    }

    /// Reads the whole log for a new RMA chat. `keep` stores a picture.
    pub fn read_whole(
        &self,
        id: &str,
        copy: bool,
        keep: impl Fn(&str, &'static str, &[u8]) -> std::io::Result<()>,
    ) -> Result<Continued, String> {
        let gone = || "This App chat is no longer available here.".to_string();
        let entry = self.entry_of(id).map_err(|_| gone())?;
        let source = self.sources.get(&entry.source_id).ok_or_else(gone)?;
        let app = entry.app.name();
        if entry.conflict {
            return Err(format!(
                "There are two different copies of this chat on this computer. Open it in {app} to choose one."
            ));
        }
        if entry.archived {
            return Err(format!(
                "This chat is archived in {app}. Unarchive it there, then continue it here."
            ));
        }
        let mut file = self
            .open_log(&entry)
            .map_err(|_| "RMA could not read this App history right now.".to_string())?;
        let mut read = Reading::new(entry.app, &mut file, 0, 0).map_err(|err| err.to_string())?;
        let folder = entry.path.parent().and_then(|dir| dir.file_name());
        let folder = folder.and_then(|name| name.to_str()).unwrap_or_default();
        // Claude Code finds a chat only from the folder it filed it under.
        let files_here = |cwd: &str| {
            entry.app != AppKind::Claude
                || openremote_claude::conversations::folder_key(cwd).eq_ignore_ascii_case(folder)
        };
        let mut workspace = entry.cwd.clone().filter(|cwd| files_here(cwd));
        read.read_to_end_of_log(&keep, |value| {
            if workspace.is_none() {
                workspace = value["cwd"]
                    .as_str()
                    .filter(|cwd| files_here(cwd))
                    .map(str::to_owned);
            }
            true
        })
        .map_err(|_| "RMA could not read all of this chat. Try again.".to_string())?;
        let workspace = workspace
            .map(PathBuf::from)
            .filter(|folder| folder.is_dir())
            .ok_or_else(|| {
                format!("The folder this chat worked in is gone, so {app} can't continue it. Put the folder back, then try again.")
            })?;
        let (events, next_turn, offset) = read.finish();
        Ok(Continued {
            app: entry.app.key(),
            account: source.account.as_ref().map(|(id, _)| id.clone()),
            title: entry.title,
            titled: entry.titled,
            workspace,
            native_id: entry.native_id.clone(),
            created_at: entry.created_at,
            updated_at: entry.updated_at,
            events,
            next_turn,
            link: Link {
                source_id: entry.source_id,
                native_id: entry.native_id,
                path: entry.path,
                offset,
                seen: 0,
                copy,
                own_turns: Vec::new(),
            },
        })
    }

    /// Which chats are listed changed, though no log did.
    pub fn listed_anew(&self) {
        self.publish(&mut self.state());
    }

    pub fn link(&self, id: SessionId, continued: &Continued) -> std::io::Result<()> {
        let mut links = self.links();
        links.insert(id, continued.link.clone());
        self.save_links(&links)
    }

    /// The turns another program wrote into the chat's log since RMA last
    /// read it. RMA's own are known by the program or the turn a record names.
    /// Where a log names neither, `said` tells: it holds what was sent from
    /// RMA since then, in order, and the turn that begins with one of them is
    /// RMA's. None for a chat that does not go on with another App's log. An
    /// error is a sentence for the person: the log can't be read.
    pub fn catch_up(
        &self,
        session: &Session,
        home: Option<&Path>,
        said: &[String],
        keep: impl Fn(&str, &'static str, &[u8]) -> std::io::Result<()>,
    ) -> Result<Option<CaughtUp>, String> {
        let link = self.links().get(&session.id).cloned();
        let Some((link, app)) = link
            .filter(|link| {
                !link.copy && session.harness_session_ref.as_deref() == Some(&link.native_id)
            })
            .zip(AppKind::of(&session.harness))
        else {
            return Ok(None);
        };
        let name = app.name();
        let unread = || {
            format!(
                "RMA could not read this chat's history in {name}, so your message was not sent. Open the chat in {name} to check that it is still there, then try again."
            )
        };
        let (path, mut file) = self
            .current_log(app, session, &link, home)
            .ok_or_else(unread)?;
        if !fits(&mut file, link.offset) {
            // The App wrote the log anew. What it says now can't be told from
            // what is in the chat already, so RMA goes on from its end.
            let end = tail::latest(&mut file, None, 1, MAX_HISTORY_LINE).map_err(|_| unread())?;
            let text = format!(
                "{name} changed this chat's earlier history. Messages added there may be missing here."
            );
            return Ok(Some(CaughtUp {
                events: vec![(None, EventPayload::NoteAdded { text })],
                next_turn: session.next_turn,
                offset: end.next,
                path,
            }));
        }
        let mut read =
            Reading::new(app, &mut file, link.offset, session.next_turn).map_err(|_| unread())?;
        read.sent_here = said.iter().map(|text| text.trim().to_owned()).collect();
        read.own_turns = link.own_turns;
        read.read_to_end_of_log(&keep, |value| value["entrypoint"] != RMA_IN_CLAUDE)
            .map_err(|_| unread())?;
        let (mut events, next_turn, offset) = read.finish();
        // Notes alone are the App's bookkeeping and no turn that was missed.
        if !events.iter().any(|(_, event)| {
            matches!(
                event,
                EventPayload::MessageAdded { .. }
                    | EventPayload::ToolStarted { .. }
                    | EventPayload::ToolResult { .. }
            )
        }) {
            events.clear();
        }
        Ok(Some(CaughtUp {
            events,
            next_turn,
            offset,
            path,
        }))
    }

    /// The first of the chat's own events not yet weighed against its log,
    /// for a chat that goes on with one.
    pub fn seen(&self, id: &SessionId) -> Option<u64> {
        self.links()
            .get(id)
            .filter(|link| !link.copy)
            .map(|link| link.seen)
    }

    pub fn names(&self, id: &str) -> Result<(&'static str, String), ReadError> {
        self.entry_of(id)
            .map(|entry| (entry.app.key(), entry.native_id))
    }

    pub fn caught_up(&self, id: &SessionId, read: &CaughtUp, seen: u64) {
        let mut links = self.links();
        let Some(link) = links.get_mut(id) else {
            return;
        };
        if (link.offset, link.seen, &link.path) == (read.offset, seen, &read.path) {
            return;
        }
        link.offset = read.offset;
        link.seen = seen;
        link.path.clone_from(&read.path);
        if let Err(err) = self.save_links(&links) {
            eprintln!("session {id}: where its App's history was read to wasn't kept: {err}");
        }
    }
}

/// One pass over a log, from an offset to its end.
struct Reading<'a> {
    file: &'a mut LogFile,
    converter: Converter,
    writer: Writer,
    offset: u64,
    /// Messages RMA sent itself. The turn each one began is left out, once.
    sent_here: Vec<String>,
    skipping: bool,
    /// The names of RMA's own turns, and whether the turn being read is one:
    /// None while the log names none.
    own_turns: Vec<String>,
    own_turn: Option<bool>,
    events: Vec<Dated>,
}

impl<'a> Reading<'a> {
    fn new(
        app: AppKind,
        file: &'a mut LogFile,
        offset: u64,
        next_turn: u64,
    ) -> std::io::Result<Self> {
        Ok(Self {
            converter: converter(app, file)?,
            file,
            writer: Writer::new(next_turn),
            offset,
            sent_here: Vec::new(),
            skipping: false,
            own_turns: Vec::new(),
            own_turn: None,
            events: Vec::new(),
        })
    }

    /// Whose turn the records are from here on, where one says.
    fn follow_turn(&mut self, record: &serde_json::Value) {
        let payload = &record["payload"];
        if self.own_turns.is_empty() {
            return;
        }
        if let Some(turn) = payload["turn_id"].as_str() {
            self.own_turn = Some(self.own_turns.iter().any(|own| own == turn));
        } else if matches!(
            payload["type"].as_str(),
            Some("task_started" | "turn_started")
        ) {
            self.own_turn = None;
        }
    }

    fn read_to_end_of_log(
        &mut self,
        keep: &impl Fn(&str, &'static str, &[u8]) -> std::io::Result<()>,
        mut wanted: impl FnMut(&serde_json::Value) -> bool,
    ) -> std::io::Result<()> {
        let mut keep = |picture: &Picture| {
            let (mime, bytes) = bytes_of(picture)?;
            let sha = sha256_hex(&bytes);
            keep(&sha, mime, &bytes).ok()?;
            Some(ImageRef {
                blob: sha,
                mime: mime.into(),
            })
        };
        loop {
            let page = tail::after(self.file, self.offset, READ_AT_ONCE, MAX_HISTORY_LINE)?;
            for record in &page.records {
                if record.value.as_ref().is_some_and(|value| !wanted(value)) {
                    continue;
                }
                if let Some(value) = &record.value {
                    self.follow_turn(value);
                }
                let at = record.value.as_ref().and_then(written_at);
                for (i, step) in self
                    .converter
                    .steps(record.value.as_ref())
                    .into_iter()
                    .enumerate()
                {
                    if let Step::User { text, .. } = &step {
                        let own = self.sent_here.iter().position(|sent| sent == text.trim());
                        let own = own.filter(|_| self.own_turn.is_none());
                        self.skipping = own.map(|at| self.sent_here.remove(at)).is_some();
                    }
                    if self.own_turn.unwrap_or(self.skipping) {
                        continue;
                    }
                    let id = format!("native-{}-{i}", record.offset);
                    let written = self.writer.write(step, id, &mut keep);
                    self.events
                        .extend(written.into_iter().map(|payload| (at, payload)));
                }
            }
            self.offset = page.next;
            if !page.more || page.records.is_empty() {
                return Ok(());
            }
        }
    }

    fn finish(mut self) -> (Vec<Dated>, u64, u64) {
        let at = self.events.last().and_then(|(at, _)| *at);
        if let Some(end) = self.writer.close() {
            self.events.push((at, end));
        }
        (self.events, self.writer.turn, self.offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG_AGO: Option<Duration> = Some(Duration::from_secs(3_600));
    const NOW: Option<Duration> = Some(Duration::from_secs(1));

    fn holder(busy: Option<bool>) -> std::io::Result<Option<Holder>> {
        Ok(Some(Holder {
            place: "VS Code".into(),
            busy,
        }))
    }

    #[test]
    fn open_elsewhere_needs_evidence() {
        let vs_code = Some("VS Code".to_string());
        assert_eq!(standing(Ok(None), false, NOW), (Open::No, None, false));
        assert_eq!(
            standing(holder(Some(true)), false, LONG_AGO),
            (Open::Elsewhere, vs_code.clone(), true)
        );
        assert_eq!(
            standing(holder(None), false, LONG_AGO),
            (Open::Elsewhere, vs_code, false)
        );
        assert_eq!(
            standing(Ok(None), true, NOW),
            (Open::Elsewhere, None, true),
            "a turn is being written"
        );
    }

    #[test]
    fn silence_is_not_an_answer() {
        assert_eq!(
            standing(Ok(None), true, LONG_AGO),
            (Open::Unknown, None, false)
        );
        let failed = || Err(std::io::ErrorKind::PermissionDenied.into());
        assert_eq!(standing(failed(), false, NOW), (Open::Unknown, None, false));
    }

    #[test]
    fn turns_are_numbered_and_an_unfinished_one_is_closed() {
        let mut writer = Writer::new(4);
        let mut none = |_: &Picture| None;
        let mut write = |writer: &mut Writer, step| writer.write(step, "id".into(), &mut none);
        let user = || Step::User {
            text: "Hi".into(),
            images: vec![],
        };
        let first = write(&mut writer, user());
        assert!(matches!(first[0], EventPayload::TurnStarted { turn: 4 }));
        write(
            &mut writer,
            Step::Started {
                call: "c".into(),
                name: "Bash".into(),
                input: serde_json::Value::Null,
            },
        );
        let result = write(
            &mut writer,
            Step::Finished {
                call: "c".into(),
                name: None,
                output: "ok".into(),
                is_error: false,
                images: vec![],
            },
        );
        assert!(
            matches!(&result[0], EventPayload::ToolResult { name, turn: 4, .. } if name == "Bash")
        );
        // Said while it worked: the same turn.
        assert_eq!(write(&mut writer, user()).len(), 1);
        write(&mut writer, Step::Ended(TurnOutcome::Completed));
        assert!(write(&mut writer, Step::Ended(TurnOutcome::Completed)).is_empty());
        let next = write(&mut writer, user());
        assert!(matches!(next[0], EventPayload::TurnStarted { turn: 5 }));
        assert!(matches!(
            writer.close(),
            Some(EventPayload::TurnCompleted {
                turn: 5,
                coarse: TurnOutcome::Interrupted,
                ..
            })
        ));
        assert_eq!(writer.turn, 6);
    }
}
