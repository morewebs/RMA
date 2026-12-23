//! The outbox: what a plugin must hear even when it cannot hear it now - a
//! turn that ended, a chat deleted or taken back. Each waits in the plugin's
//! own journal, `<data dir>/plugin-events/<plugin id>.jsonl`, until the
//! plugin has answered, so it outlives a crash of either side and a plugin
//! that is off for a while.
//!
//! A turn's words stay in the chat's transcript, and the journal names the
//! turn; only words the transcript does not hold are kept here. A turn is
//! noted as it opens, and a deletion before it happens: what a crash left
//! half done is settled from the store at the next start.
//!
//! The courier sends each chat's events in order, and a few chats' side by
//! side.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use openremote_core::{EventPayload, SessionId, TurnOutcome, fsx, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::{PluginRuntime, hooks, manifest};
use crate::supervisor::{Undo, lock_recovering};

/// How long a plugin has to answer one event.
const ANSWER_TIME: Duration = Duration::from_secs(60);
/// What waited over a restart goes out once the daemon has settled.
const BOOT_PAUSE: Duration = Duration::from_secs(15);
/// A plugin just stopped for a change stays down while its files are swapped.
const CHANGE_PAUSE: Duration = Duration::from_secs(5);
/// How soon the integration level is looked at again while it holds turns.
const DIRECT_PAUSE: Duration = Duration::from_secs(60);
/// The pauses between tries; the last one repeats.
const PAUSES: [u64; 5] = [5, 30, 120, 600, 3600];
/// How often a turn's end is sent to a plugin that takes repeats.
const TURN_TRIES: u32 = 8;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const TURN_KEPT_MS: i64 = 14 * DAY_MS;
const UNDO_KEPT_MS: i64 = 90 * DAY_MS;
/// The most events that wait for one plugin.
const MOST_WAITING: usize = 1_000;
/// The most chats remembered as told to one plugin.
const MOST_HEARD: usize = 5_000;
/// The chats one plugin is told of at once.
const SIDE_BY_SIDE: usize = 4;
const COMPACT_AT: usize = 1024 * 1024;

/// A chat as plugins are told of it. The id is text: a chat in an App's own
/// terminal has no session here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatFacts {
    pub id: String,
    pub workspace: Option<PathBuf>,
    pub harness: String,
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

/// What opened a turn. Decided as it opens: the App's list of commands may be
/// another one by the time the turn is told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    #[default]
    Message,
    Command,
}

/// The words of a turn that is in no transcript of RMA's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inline {
    pub user: String,
    pub assistant: String,
}

/// A turn that closed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ended {
    pub turn: u64,
    pub outcome: TurnOutcome,
    #[serde(default)]
    pub kind: TurnKind,
    /// The transcript's own event of it; none for a turn the daemon did not
    /// live to close, and for one with `inline` words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// What a turn with no message of its own was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<Inline>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
enum What {
    /// A turn that has not closed.
    Open {
        turn: u64,
        #[serde(default)]
        kind: TurnKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        continued: Option<String>,
    },
    Ended(Ended),
    /// About to happen: nothing to tell until the store says it did.
    Deleting,
    Deleted,
    Rewinding {
        from_turn: u64,
    },
    Rewound {
        from_turn: u64,
    },
}

impl What {
    fn ready(&self) -> bool {
        matches!(self, Self::Ended(_) | Self::Deleted | Self::Rewound { .. })
    }

    fn turn(&self) -> Option<u64> {
        match self {
            Self::Open { turn, .. } => Some(*turn),
            Self::Ended(ended) => Some(ended.turn),
            _ => None,
        }
    }

    fn kept_ms(&self) -> i64 {
        match self {
            Self::Ended(_) => TURN_KEPT_MS,
            _ => UNDO_KEPT_MS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// The plugin tells a repeat by it.
    id: String,
    chat: ChatFacts,
    /// When it happened, in ms.
    at: i64,
    /// How often it was written to the plugin.
    #[serde(default)]
    sent: u32,
    what: What,
}

impl Entry {
    fn new(chat: ChatFacts, at: i64, what: What) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            chat,
            at,
            sent: 0,
            what,
        }
    }
}

/// One line of a journal.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Line {
    /// The plugin was told of this chat.
    Heard {
        chat: ChatFacts,
    },
    /// An event, or what became of the one with its id.
    Put {
        entry: Entry,
    },
    /// About to be written to the plugin for the `n`th time.
    Sent {
        id: String,
        n: u32,
    },
    Done {
        id: String,
    },
}

/// One plugin's journal, and where its deliveries stand.
struct Mailbox {
    /// None for an id that names no file: kept in memory alone.
    path: Option<PathBuf>,
    size: usize,
    compact_at: usize,
    waiting: Vec<Entry>,
    /// The chats the plugin was told of, and in what order.
    heard: HashMap<String, (u64, ChatFacts)>,
    next_heard: u64,
    /// The chats an event of which is with the plugin now.
    busy: HashSet<String>,
    /// Nothing goes to the plugin before this, and how often in a row it
    /// could not be reached.
    paused: Option<Instant>,
    unreached: usize,
    /// How often an event's answer was no good, and when it goes again.
    again: HashMap<String, (usize, Instant)>,
}

impl Mailbox {
    fn load(path: Option<PathBuf>) -> Self {
        let mut mailbox = Self {
            path,
            size: 0,
            compact_at: COMPACT_AT,
            waiting: Vec::new(),
            heard: HashMap::new(),
            next_heard: 0,
            busy: HashSet::new(),
            paused: None,
            unreached: 0,
            again: HashMap::new(),
        };
        let bytes = match mailbox.path.as_deref().map(std::fs::read) {
            Some(Ok(bytes)) => bytes,
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("plugin events: the journal can't be read: {e}");
                return mailbox;
            }
            _ => return mailbox,
        };
        let text = String::from_utf8_lossy(&bytes);
        // A write a crash cut short leaves half a line at the end.
        let mut torn = !text.is_empty() && !text.ends_with('\n');
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match serde_json::from_str(line) {
                Ok(line) => mailbox.apply(line),
                Err(_) => torn = true,
            }
        }
        mailbox.size = bytes.len();
        if torn || mailbox.size > COMPACT_AT {
            mailbox.compact();
        }
        mailbox
    }

    fn apply(&mut self, line: Line) {
        match line {
            Line::Heard { chat } => {
                self.next_heard += 1;
                self.heard.insert(chat.id.clone(), (self.next_heard, chat));
                if self.heard.len() > MOST_HEARD {
                    let oldest = self.heard.iter().min_by_key(|(_, (order, _))| *order);
                    if let Some(id) = oldest.map(|(id, _)| id.clone()) {
                        self.heard.remove(&id);
                    }
                }
            }
            Line::Put { entry } => match self.waiting.iter_mut().find(|e| e.id == entry.id) {
                Some(old) => *old = entry,
                None => self.waiting.push(entry),
            },
            Line::Sent { id, n } => {
                if let Some(entry) = self.waiting.iter_mut().find(|e| e.id == id) {
                    entry.sent = n;
                }
            }
            Line::Done { id } => {
                self.again.remove(&id);
                self.waiting.retain(|e| e.id != id);
            }
        }
    }

    /// Write lines and take them in. A disk that fails costs the record its
    /// life beyond this process, not the delivery.
    fn record(&mut self, lines: Vec<Line>) {
        let mut text = String::new();
        for line in &lines {
            text.push_str(&serde_json::to_string(line).expect("a journal line serializes"));
            text.push('\n');
        }
        lines.into_iter().for_each(|line| self.apply(line));
        let Some(path) = self.path.as_deref().filter(|_| !text.is_empty()) else {
            return;
        };
        if let Err(e) = append(path, &text) {
            eprintln!("plugin events: {} can't be written: {e}", path.display());
        }
        self.size += text.len();
        if self.size > self.compact_at {
            self.compact();
        }
    }

    /// Write the journal anew with what still counts.
    fn compact(&mut self) {
        let mut heard: Vec<_> = self.heard.values().collect();
        heard.sort_by_key(|(order, _)| *order);
        let heard = heard
            .into_iter()
            .map(|(_, chat)| Line::Heard { chat: chat.clone() });
        let waiting = self.waiting.iter().map(|entry| Line::Put {
            entry: entry.clone(),
        });
        let mut text = String::new();
        for line in heard.chain(waiting) {
            text.push_str(&serde_json::to_string(&line).expect("a journal line serializes"));
            text.push('\n');
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if let Err(e) = fsx::write_private(path, text.as_bytes()) {
            eprintln!("plugin events: {} can't be written: {e}", path.display());
        }
        self.size = text.len();
        self.compact_at = COMPACT_AT.max(2 * self.size);
    }

    /// Lines for a chat the plugin is told of, when that is news.
    fn note_heard(&self, chat: &ChatFacts) -> Option<Line> {
        let known = self.heard.get(&chat.id).is_some_and(|(_, c)| c == chat);
        (!known).then(|| Line::Heard { chat: chat.clone() })
    }

    /// Drop the oldest events past the most that may wait.
    fn trim(&mut self) {
        let ready = self.waiting.iter().filter(|e| e.what.ready()).count();
        let over: Vec<Line> = self
            .waiting
            .iter()
            .filter(|e| e.what.ready() && !self.busy.contains(&e.chat.id))
            .take(ready.saturating_sub(MOST_WAITING))
            .map(|e| Line::Done { id: e.id.clone() })
            .collect();
        if !over.is_empty() {
            eprintln!("plugin events: {} dropped, too many wait", over.len());
            self.record(over);
        }
    }

    fn expire(&mut self, now: i64) {
        let old: Vec<Line> = self
            .waiting
            .iter()
            .filter(|e| e.what.ready() && now - e.at > e.what.kept_ms())
            .map(|e| Line::Done { id: e.id.clone() })
            .collect();
        if !old.is_empty() {
            eprintln!("plugin events: {} given up, too old", old.len());
            self.record(old);
        }
    }

    fn open_turn(&self, chat: &str, turn: u64) -> Option<&Entry> {
        self.waiting.iter().find(|e| {
            e.chat.id == chat && matches!(e.what, What::Open { turn: t, .. } if t == turn)
        })
    }

    /// The events to send now, each chat's first, marked as under way; and
    /// when to look again.
    fn due(&mut self, now: Instant, direct: bool) -> (Vec<Entry>, Option<Instant>) {
        if let Some(until) = self.paused.filter(|until| *until > now) {
            let waits = self.waiting.iter().any(|e| e.what.ready());
            return (Vec::new(), waits.then_some(until));
        }
        let (mut due, mut wake) = (Vec::new(), None::<Instant>);
        let mut sooner = |at: Instant| wake = Some(wake.map_or(at, |w| w.min(at)));
        let mut seen = HashSet::new();
        for entry in self.waiting.iter().filter(|e| e.what.ready()) {
            if !seen.insert(entry.chat.id.as_str()) || self.busy.contains(&entry.chat.id) {
                continue;
            }
            if direct && entry.what.turn().is_some() {
                sooner(now + DIRECT_PAUSE);
                continue;
            }
            if let Some((_, at)) = self.again.get(&entry.id).filter(|(_, at)| *at > now) {
                sooner(*at);
                continue;
            }
            if self.busy.len() + due.len() < SIDE_BY_SIDE {
                due.push(entry.clone());
            }
        }
        self.busy.extend(due.iter().map(|e| e.chat.id.clone()));
        (due, wake)
    }

    /// What came of sending an event. It may be gone: its chat was deleted
    /// while the plugin had it.
    fn answered(&mut self, entry: &Entry, came: &Came, now: Instant) {
        self.busy.remove(&entry.chat.id);
        if !matches!(came, Came::Unreached) {
            self.unreached = 0;
        }
        match came {
            Came::Done => {
                if self.waiting.iter().any(|e| e.id == entry.id) {
                    self.record(vec![Line::Done {
                        id: entry.id.clone(),
                    }]);
                }
            }
            Came::Again => {
                let fails = self.again.get(&entry.id).map_or(0, |(n, _)| *n);
                let next = (fails + 1, now + pause(fails));
                if self.waiting.iter().any(|e| e.id == entry.id) {
                    self.again.insert(entry.id.clone(), next);
                }
            }
            Came::Unreached => {
                // Those sent side by side fail together: one pause for all.
                if self.paused.is_none_or(|until| until <= now) {
                    self.paused = Some(now + pause(self.unreached));
                    self.unreached += 1;
                }
            }
        }
    }

    /// The chat was deleted or taken back, or was not after all: what waited
    /// to say so may go, and turns that are no more go unsaid.
    fn settle(&mut self, chat: &str, undo: Undo, happened: bool) {
        let before = self.waiting.len();
        let mut said = false;
        self.waiting.retain_mut(|e| {
            if e.chat.id != chat {
                return true;
            }
            match (&e.what, undo) {
                (What::Deleting, Undo::Chat { .. }) => {
                    e.what = What::Deleted;
                    said = true;
                    happened
                }
                (What::Rewinding { from_turn }, Undo::Turns { from, .. }) if *from_turn == from => {
                    e.what = What::Rewound { from_turn: from };
                    said = true;
                    happened
                }
                (What::Deleted, _) => true,
                (_, Undo::Chat { .. }) => !happened,
                (what, Undo::Turns { from, .. }) => {
                    !happened || what.turn().is_none_or(|turn| turn < from)
                }
            }
        });
        let forgot =
            happened && matches!(undo, Undo::Chat { .. }) && self.heard.remove(chat).is_some();
        // Written anew, so words kept here go with what they were about.
        if said || forgot || self.waiting.len() != before {
            self.compact();
        }
    }
}

fn pause(fails: usize) -> Duration {
    Duration::from_secs(PAUSES[fails.min(PAUSES.len() - 1)])
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        fsx::create_private_dir(dir)?;
    }
    let mut file = crate::receipts::open_private_append(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_data()
}

/// What came of handing an event to a plugin.
enum Came {
    /// Answered, or not to be sent again.
    Done,
    /// To be sent again after a pause.
    Again,
    /// The plugin's code never saw it.
    Unreached,
}

/// Every plugin's mailbox.
pub struct Outbox {
    dir: PathBuf,
    boxes: Mutex<BTreeMap<String, Mailbox>>,
    woken: Arc<Notify>,
    closed: AtomicBool,
}

impl Outbox {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("plugin-events"),
            boxes: Mutex::default(),
            woken: Arc::default(),
            closed: AtomicBool::new(false),
        }
    }

    /// A plugin's journal, directly inside the outbox's folder whatever the
    /// id holds.
    fn path(&self, plugin: &str) -> Option<PathBuf> {
        let named = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '@' | '~');
        let safe = !plugin.is_empty()
            && plugin.len() <= 200
            && !plugin.starts_with('.')
            && !plugin.contains("..")
            && plugin.chars().all(named);
        safe.then(|| self.dir.join(format!("{plugin}.jsonl")))
    }

    fn boxes(&self) -> MutexGuard<'_, BTreeMap<String, Mailbox>> {
        lock_recovering(&self.boxes)
    }

    fn with<R>(&self, plugin: &str, act: impl FnOnce(&mut Mailbox) -> R) -> R {
        let mut boxes = self.boxes();
        let mailbox = boxes
            .entry(plugin.to_string())
            .or_insert_with(|| Mailbox::load(self.path(plugin)));
        act(mailbox)
    }

    /// The plugin is told of this chat: it hears of the chat's end too.
    pub fn heard(&self, plugin: &str, chat: &ChatFacts) {
        self.with(plugin, |mailbox| {
            let news = mailbox.note_heard(chat);
            mailbox.record(news.into_iter().collect());
        });
    }

    /// A turn the plugin will be told the end of has opened.
    pub fn opened(
        &self,
        plugin: &str,
        chat: &ChatFacts,
        turn: u64,
        kind: TurnKind,
        continued: Option<String>,
    ) {
        let what = What::Open {
            turn,
            kind,
            continued,
        };
        let entry = Entry::new(chat.clone(), now_ms(), what);
        self.with(plugin, |mailbox| mailbox.record(vec![Line::Put { entry }]));
    }

    /// A turn closed: the plugin is told, now or when it can be.
    pub fn ended(&self, plugin: &str, chat: &ChatFacts, at: i64, ended: Ended) {
        self.with(plugin, |mailbox| {
            let open = mailbox.open_turn(&chat.id, ended.turn);
            let id = open.map(|e| e.id.clone());
            let mut entry = Entry::new(chat.clone(), at, What::Ended(ended));
            entry.id = id.unwrap_or(entry.id);
            mailbox.record(vec![Line::Put { entry }]);
            mailbox.trim();
        });
        self.woken.notify_one();
    }

    /// A turn that was noted as open is not to be told after all.
    pub fn unopen(&self, plugin: &str, chat: &str, turn: u64) {
        self.with(plugin, |mailbox| {
            if let Some(id) = mailbox.open_turn(chat, turn).map(|e| e.id.clone()) {
                mailbox.record(vec![Line::Done { id }]);
            }
        });
    }

    /// The plugins that were noted this turn's opening.
    pub fn opened_for(&self, chat: &str, turn: u64) -> Vec<String> {
        let boxes = self.boxes();
        let open = boxes
            .iter()
            .filter(|(_, mailbox)| mailbox.open_turn(chat, turn).is_some());
        open.map(|(plugin, _)| plugin.clone()).collect()
    }

    /// The chat as this plugin last heard of it.
    pub fn told_of(&self, plugin: &str, chat: &str) -> Option<ChatFacts> {
        self.with(plugin, |m| m.heard.get(chat).map(|(_, c)| c.clone()))
    }

    /// The chat is about to be deleted or taken back. Nothing is said before
    /// `undone`.
    pub fn undoing(&self, plugin: &str, chat: ChatFacts, undo: Undo) {
        let (at, what) = match undo {
            Undo::Chat { at } => (at, What::Deleting),
            Undo::Turns { from, at } => (at, What::Rewinding { from_turn: from }),
        };
        let mut entry = Entry::new(chat, at, what);
        self.with(plugin, |mailbox| {
            // Tried before, and what came of it was never saved: one event.
            let tried = mailbox
                .waiting
                .iter()
                .find(|e| e.chat.id == entry.chat.id && e.what == entry.what);
            if let Some(tried) = tried {
                entry.id = tried.id.clone();
            }
            mailbox.record(vec![Line::Put { entry }]);
        });
    }

    /// Whether it did happen, for every plugin.
    pub fn undone(&self, chat: &str, undo: Undo, happened: bool) {
        for mailbox in self.boxes().values_mut() {
            mailbox.settle(chat, undo, happened);
            mailbox.trim();
        }
        self.woken.notify_one();
    }

    /// The plugin changed and was stopped; its events go on in a moment.
    pub fn changed(&self, plugin: &str) {
        self.resume(plugin, Some(Instant::now() + CHANGE_PAUSE));
    }

    /// What kept the plugin from hearing may be over: try now.
    pub fn retry(&self, plugin: &str) {
        self.resume(plugin, None);
    }

    fn resume(&self, plugin: &str, paused: Option<Instant>) {
        if let Some(mailbox) = self.boxes().get_mut(plugin) {
            mailbox.paused = paused;
            mailbox.unreached = 0;
            mailbox.again.clear();
        }
        self.woken.notify_one();
    }

    /// The plugin was removed, and everything kept for it goes.
    pub fn forget(&self, plugin: &str) {
        let mut boxes = self.boxes();
        boxes.remove(plugin);
        if let Some(path) = self.path(plugin) {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    eprintln!("plugin events: {} can't be removed: {e}", path.display());
                }
                _ => {}
            }
        }
    }

    /// The daemon is exiting: nothing more is sent, and what waits is on disk.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Note that an event is about to be written to the plugin, and for the
    /// how-manyth time; None when it no longer waits.
    fn sending(&self, plugin: &str, id: &str) -> Option<u32> {
        let mut boxes = self.boxes();
        let mailbox = boxes.get_mut(plugin)?;
        let n = mailbox.waiting.iter().find(|e| e.id == id)?.sent + 1;
        let id = id.to_string();
        mailbox.record(vec![Line::Sent { id, n }]);
        Some(n)
    }

    fn answered(&self, plugin: &str, entry: &Entry, came: &Came) {
        if let Some(mailbox) = self.boxes().get_mut(plugin) {
            mailbox.answered(entry, came, Instant::now());
        }
        self.woken.notify_one();
    }
}

impl PluginRuntime {
    /// Settle what the last run left half done. Before any turn of this one.
    pub fn recover_events(&self) {
        let plugins: Vec<String> = {
            let store = lock_recovering(&self.store);
            store.installed_plugins().iter().map(|p| p.id()).collect()
        };
        let (mut undos, mut open) = (Vec::new(), Vec::new());
        for plugin in plugins {
            self.outbox.with(&plugin, |mailbox| {
                if !mailbox.waiting.is_empty() {
                    mailbox.paused = Some(Instant::now() + BOOT_PAUSE);
                }
                for entry in &mailbox.waiting {
                    let Some(chat) = SessionId::parse(&entry.chat.id) else {
                        continue;
                    };
                    let at = entry.at;
                    match &entry.what {
                        What::Deleting => undos.push((chat, Undo::Chat { at })),
                        What::Rewinding { from_turn } => {
                            let from = *from_turn;
                            undos.push((chat, Undo::Turns { from, at }));
                        }
                        What::Open {
                            turn,
                            kind,
                            continued,
                        } => {
                            let ended = Ended {
                                turn: *turn,
                                outcome: TurnOutcome::Interrupted,
                                kind: *kind,
                                seq: None,
                                continued: continued.clone(),
                                inline: None,
                            };
                            open.push((plugin.clone(), entry.chat.clone(), chat, ended));
                        }
                        _ => {}
                    }
                }
            });
        }
        for (chat, undo) in undos {
            self.settle_undo(&chat, undo);
        }
        for (plugin, facts, chat, mut ended) in open {
            let events = lock_recovering(&self.store).events_after(&chat, None);
            let Ok(events) = events else {
                self.outbox.unopen(&plugin, &facts.id, ended.turn);
                continue;
            };
            let closed = events.iter().rev().find_map(|event| match event.payload {
                EventPayload::TurnCompleted { turn, coarse, .. } if turn == ended.turn => {
                    Some((event, coarse))
                }
                _ => None,
            });
            if let Some((event, outcome)) = closed {
                ended.seq = Some(event.seq);
                ended.outcome = outcome;
            }
            // One that was cut off ended with the last thing kept of it.
            let last = closed.map(|(event, _)| event).or(events.last());
            let at = last.and_then(|event| event.at).unwrap_or_else(now_ms);
            // Rewound since this was noted: the turn is not there to tell.
            if self
                .outbox
                .opened_for(&facts.id, ended.turn)
                .contains(&plugin)
            {
                self.outbox.ended(&plugin, &facts, at, ended);
            }
        }
    }

    /// Whether a chat was deleted or taken back, as the store has it, told to
    /// the outbox. Returns it.
    pub fn settle_undo(&self, chat: &SessionId, undo: Undo) -> bool {
        let happened = {
            let store = lock_recovering(&self.store);
            match undo {
                Undo::Chat { .. } => store.tombstoned(chat),
                Undo::Turns { from, at } => store.events_after(chat, None).is_ok_and(|events| {
                    !events.iter().any(|event| {
                        let turn = match &event.payload {
                            EventPayload::TurnStarted { turn } => Some(*turn),
                            EventPayload::MessageAdded { message } => Some(message.turn),
                            _ => None,
                        };
                        turn.is_some_and(|turn| turn >= from)
                            && event.at.is_none_or(|then| then <= at)
                    })
                }),
            }
        };
        self.outbox.undone(&chat.to_string(), undo, happened);
        happened
    }

    /// Send what waits, for as long as the daemon runs.
    pub fn start_courier(self: &Arc<Self>) {
        let (weak, woken) = (Arc::downgrade(self), Arc::clone(&self.outbox.woken));
        tokio::spawn(async move {
            loop {
                let Some(runtime) = weak.upgrade().filter(|r| !r.outbox.is_closed()) else {
                    return;
                };
                let wake = runtime.send_due();
                drop(runtime);
                let later = async {
                    match wake {
                        Some(at) => tokio::time::sleep_until(at.into()).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    () = later => {}
                    () = woken.notified() => {}
                }
            }
        });
    }

    fn send_due(self: &Arc<Self>) -> Option<Instant> {
        let (on, direct) = {
            let store = lock_recovering(&self.store);
            let on = store.installed_plugins().into_iter().filter(|p| p.enabled);
            let on: Vec<String> = on.map(|p| p.id()).collect();
            (on, store.integration_level().is_direct())
        };
        let mut wake: Option<Instant> = None;
        let mut boxes = self.outbox.boxes();
        for plugin in on {
            let Some(mailbox) = boxes.get_mut(&plugin) else {
                continue;
            };
            mailbox.expire(now_ms());
            let (due, again) = mailbox.due(Instant::now(), direct);
            wake = [wake, again].into_iter().flatten().min();
            for entry in due {
                let (runtime, plugin) = (Arc::clone(self), plugin.clone());
                tokio::spawn(async move {
                    let came = runtime.deliver(&plugin, &entry).await;
                    // Cut off by the daemon's own exit: the journal has it as
                    // sent and unanswered, and the next start goes on there.
                    if !runtime.outbox.is_closed() {
                        runtime.outbox.answered(&plugin, &entry, &came);
                    }
                });
            }
        }
        wake
    }

    async fn deliver(&self, id: &str, entry: &Entry) -> Came {
        let Some((hook, mut params)) = self.told(entry) else {
            return Came::Done;
        };
        // It may have been updated to a version that no longer asks for this.
        if !self
            .plugin(id)
            .is_some_and(|plugin| super::hears(&plugin, hook))
        {
            return Came::Done;
        }
        let reached = match self.reach(id, hook).await {
            Ok(reached) => reached,
            Err(why) => {
                eprintln!("plugin {id}: {hook} waits: {why}");
                return Came::Unreached;
            }
        };
        let turn = matches!(entry.what, What::Ended(_));
        if turn && entry.sent > 0 && !reached.takes_repeats() {
            eprintln!("plugin {id}: {hook} was cut off and is not sent again");
            return Came::Done;
        }
        let Some(attempt) = self.outbox.sending(id, &entry.id) else {
            return Came::Done;
        };
        params["event"] = json!({"id": entry.id, "at": entry.at, "attempt": attempt});
        let Err(e) = reached.ask(params, ANSWER_TIME).await else {
            return Came::Done;
        };
        let hopeless = matches!(e.code, -32601 | -32602);
        let last = hopeless || attempt >= TURN_TRIES || !reached.takes_repeats();
        if turn && last {
            eprintln!("plugin {id}: {hook}: {e}");
            return Came::Done;
        }
        eprintln!("plugin {id}: {hook} is sent again later: {e}");
        Came::Again
    }

    /// An event as its plugin is told it; None when there is nothing to tell.
    fn told(&self, entry: &Entry) -> Option<(&'static str, Value)> {
        let chat = &entry.chat;
        match &entry.what {
            What::Deleted => Some((
                manifest::CHAT_DELETED,
                json!({"chat": chat, "deleted_at": entry.at}),
            )),
            What::Rewound { from_turn } => Some((
                manifest::CHAT_REWOUND,
                json!({"chat": chat, "from_turn": from_turn}),
            )),
            What::Ended(ended) => {
                let (user, assistant, origin) = match &ended.inline {
                    Some(words) => (words.user.clone(), words.assistant.clone(), None),
                    None => self.transcript(entry, ended)?,
                };
                if user.is_empty() && assistant.is_empty() {
                    return None;
                }
                Some((
                    manifest::TURN_END,
                    json!({
                        "chat": chat,
                        "turn": ended.turn,
                        "outcome": ended.outcome,
                        "origin": origin,
                        "user": hooks::side(&user),
                        "assistant": hooks::side(&assistant),
                    }),
                ))
            }
            _ => None,
        }
    }

    /// A turn's words, read as it is sent. None when the turn is no more: its
    /// number and its place in the log may both be another turn's by now.
    fn transcript(&self, entry: &Entry, ended: &Ended) -> Option<hooks::Said> {
        let chat = SessionId::parse(&entry.chat.id)?;
        let events = lock_recovering(&self.store)
            .events_after(&chat, None)
            .ok()?;
        let same = ended.seq.is_none_or(|seq| {
            events.iter().any(|event| {
                event.seq == seq
                    && event.at.is_none_or(|at| at == entry.at)
                    && matches!(event.payload,
                        EventPayload::TurnCompleted { turn, .. } if turn == ended.turn)
            })
        });
        if !same {
            return None;
        }
        let (mut user, assistant, origin) = hooks::said(&events, ended.turn);
        if user.is_empty() {
            user = ended.continued.clone().unwrap_or_default();
        }
        Some((user, assistant, origin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(id: &str) -> ChatFacts {
        ChatFacts {
            id: id.into(),
            workspace: Some("/code/site".into()),
            harness: "claude".into(),
            model: None,
            terminal: false,
        }
    }

    fn ended(turn: u64) -> Ended {
        Ended {
            turn,
            outcome: TurnOutcome::Completed,
            kind: TurnKind::Message,
            seq: Some(turn * 10),
            continued: None,
            inline: None,
        }
    }

    /// The same folder, as the next start of the daemon finds it.
    fn reopened(dir: &tempfile::TempDir) -> Outbox {
        Outbox::new(dir.path())
    }

    fn waiting(outbox: &Outbox) -> Vec<What> {
        outbox.with("p@local", |m| {
            m.waiting.iter().map(|e| e.what.clone()).collect()
        })
    }

    #[test]
    fn a_turn_keeps_its_id_from_its_opening_to_its_end_over_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let chat = facts("a");
        let outbox = reopened(&dir);
        let words = Some("carry on".to_string());
        outbox.opened("p@local", &chat, 3, TurnKind::Message, words.clone());
        let id = outbox.with("p@local", |m| m.waiting[0].id.clone());

        let outbox = reopened(&dir);
        let open = What::Open {
            turn: 3,
            kind: TurnKind::Message,
            continued: words,
        };
        assert_eq!(waiting(&outbox), [open]);
        assert_eq!(outbox.opened_for("a", 3), ["p@local"]);
        outbox.ended("p@local", &chat, 5, ended(3));
        assert_eq!(outbox.sending("p@local", &id), Some(1));

        let outbox = reopened(&dir);
        assert_eq!(waiting(&outbox), [What::Ended(ended(3))]);
        assert_eq!(outbox.sending("p@local", &id), Some(2));
        outbox.with("p@local", |m| {
            let entry = m.waiting[0].clone();
            m.answered(&entry, &Came::Done, Instant::now());
        });
        assert!(waiting(&reopened(&dir)).is_empty());
    }

    #[test]
    fn a_write_cut_short_loses_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = reopened(&dir);
        outbox.ended("p@local", &facts("a"), 1, ended(1));
        let path = outbox.path("p@local").unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str(r#"{"op":"put","entry":{"id":"to"#);
        std::fs::write(&path, text).unwrap();

        let outbox = reopened(&dir);
        assert_eq!(waiting(&outbox), [What::Ended(ended(1))]);
        outbox.ended("p@local", &facts("a"), 2, ended(2));
        let kept = waiting(&reopened(&dir));
        assert_eq!(kept, [What::Ended(ended(1)), What::Ended(ended(2))]);
    }

    #[test]
    fn a_deleted_chat_s_turns_go_unsaid_and_its_words_leave_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = reopened(&dir);
        let (chat, other) = (facts("a"), facts("b"));
        outbox.heard("p@local", &chat);
        outbox.heard("p@local", &other);
        let words = Some("secret plans".to_string());
        outbox.opened("p@local", &chat, 1, TurnKind::Message, words);
        outbox.ended("p@local", &other, 1, ended(1));
        let undo = Undo::Chat { at: 9 };
        outbox.undoing("p@local", chat.clone(), undo);
        outbox.undone("a", undo, true);

        let outbox = reopened(&dir);
        assert_eq!(waiting(&outbox), [What::Ended(ended(1)), What::Deleted]);
        assert_eq!(outbox.told_of("p@local", "a"), None);
        assert_eq!(outbox.told_of("p@local", "b"), Some(other));
        let file = std::fs::read_to_string(outbox.path("p@local").unwrap()).unwrap();
        assert!(!file.contains("secret plans"), "{file}");
    }

    #[test]
    fn a_deletion_that_was_refused_says_nothing_and_drops_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = reopened(&dir);
        outbox.ended("p@local", &facts("a"), 1, ended(1));
        let undo = Undo::Chat { at: 9 };
        outbox.undoing("p@local", facts("a"), undo);
        outbox.undone("a", undo, false);
        assert_eq!(waiting(&reopened(&dir)), [What::Ended(ended(1))]);
    }

    #[test]
    fn a_rewind_drops_the_undone_turns_alone() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = reopened(&dir);
        for turn in 1..=3 {
            outbox.ended("p@local", &facts("a"), turn as i64, ended(turn));
        }
        let undo = Undo::Turns { from: 2, at: 9 };
        outbox.undoing("p@local", facts("a"), undo);
        outbox.undone("a", undo, true);
        let kept = waiting(&reopened(&dir));
        assert_eq!(
            kept,
            [What::Ended(ended(1)), What::Rewound { from_turn: 2 }]
        );
    }

    #[test]
    fn a_chat_s_events_go_one_by_one_and_only_so_many_chats_at_once() {
        let mut mailbox = Mailbox::load(None);
        let put = |chat: &str, turn| Line::Put {
            entry: Entry::new(facts(chat), now_ms(), What::Ended(ended(turn))),
        };
        mailbox.record(vec![put("a", 1), put("a", 2)]);
        mailbox.record(["b", "c", "d", "e"].map(|chat| put(chat, 1)).into());
        let now = Instant::now();
        let (due, _) = mailbox.due(now, false);
        let chats: Vec<&str> = due.iter().map(|e| e.chat.id.as_str()).collect();
        assert_eq!(chats, ["a", "b", "c", "d"]);
        assert!(mailbox.due(now, false).0.is_empty());

        // The first of `a` failed: its second waits behind it.
        mailbox.answered(&due[0], &Came::Again, now);
        let (next, wake) = mailbox.due(now, false);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].chat.id, "e");
        assert_eq!(wake, Some(now + pause(0)));
        mailbox.answered(&next[0], &Came::Done, now);
        let (again, _) = mailbox.due(now + pause(0), false);
        assert_eq!(again[0].id, due[0].id);
        mailbox.answered(&again[0], &Came::Done, now);
        let (second, _) = mailbox.due(now, false);
        assert_eq!(second[0].what.turn(), Some(2));
    }

    #[test]
    fn a_plugin_out_of_reach_pauses_whole_and_direct_holds_turns_only() {
        let mut mailbox = Mailbox::load(None);
        let entry = Entry::new(facts("a"), now_ms(), What::Ended(ended(1)));
        let deleted = Entry::new(facts("b"), now_ms(), What::Deleted);
        mailbox.record(vec![Line::Put { entry }, Line::Put { entry: deleted }]);
        let now = Instant::now();
        let (due, wake) = mailbox.due(now, true);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].what, What::Deleted);
        assert_eq!(wake, Some(now + DIRECT_PAUSE));
        mailbox.answered(&due[0], &Came::Unreached, now);
        let (due, wake) = mailbox.due(now, false);
        assert!(due.is_empty());
        assert_eq!(wake, Some(now + pause(0)));
        assert_eq!(mailbox.waiting.iter().map(|e| e.sent).max(), Some(0));
    }

    #[test]
    fn too_many_and_too_old_events_go_oldest_first() {
        let mut mailbox = Mailbox::load(None);
        let now = 100 * DAY_MS;
        let put = |at, what| Line::Put {
            entry: Entry::new(facts("a"), at, what),
        };
        mailbox.record(vec![
            put(now - 15 * DAY_MS, What::Ended(ended(1))),
            put(now - 15 * DAY_MS, What::Deleted),
            put(now, What::Ended(ended(2))),
        ]);
        mailbox.expire(now);
        let kept: Vec<What> = mailbox.waiting.iter().map(|e| e.what.clone()).collect();
        assert_eq!(kept, [What::Deleted, What::Ended(ended(2))]);

        let more = (0..MOST_WAITING as u64).map(|turn| put(now, What::Ended(ended(turn))));
        mailbox.record(more.collect());
        mailbox.trim();
        assert_eq!(mailbox.waiting.len(), MOST_WAITING);
        assert_eq!(mailbox.waiting[0].what, What::Ended(ended(0)));
    }

    fn session() -> openremote_core::Session {
        openremote_core::Session {
            app_account_id: None,
            id: SessionId::new(),
            harness: "claude".into(),
            workspace: None,
            status: openremote_core::SessionStatus::Working,
            model: None,
            endpoint_id: None,
            effort: None,
            permission_mode: None,
            harness_session_ref: None,
            created_at: 0,
            updated_at: 0,
            last_error: None,
            next_turn: 1,
            fast: false,
            approved_tools: Vec::new(),
            executor: None,
            title: None,
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            carry_transcript: None,
            bot_id: None,
            participant_bot_ids: Vec::new(),
            brief_mode: None,
            imported_from: None,
            pinned: false,
            parent: None,
        }
    }

    /// What a crash left half done: a turn that was open, a chat deleted
    /// before anyone could be told, and one whose deletion never came to be.
    #[test]
    fn the_next_start_settles_what_a_crash_left_from_the_store() {
        use openremote_core::{DeviceId, PluginScope, Store, store::Tombstone};
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().to_path_buf()).unwrap();
        let plugin = super::super::scope::tests::record("notes", PluginScope::Machine, None);
        let plugin_id = plugin.id();
        store.put_installed_plugin(plugin).unwrap();
        let (cut, gone, kept) = (session(), session(), session());
        for s in [&cut, &gone, &kept] {
            let created = EventPayload::SessionCreated { session: s.clone() };
            store.append(s.id, created).unwrap();
        }
        let message = openremote_core::ChatMessage {
            id: "m".into(),
            turn: 1,
            role: openremote_core::MessageRole::User,
            text: "paint the shed".into(),
            origin: None,
            images: Vec::new(),
        };
        let opening = vec![
            EventPayload::TurnStarted { turn: 1 },
            EventPayload::MessageAdded { message },
        ];
        store.append_batch(cut.id, opening).unwrap();
        let last = store.events_after(&cut.id, None).unwrap().pop().unwrap();

        let outbox = reopened(&dir);
        let facts = |s: &openremote_core::Session| facts(&s.id.to_string());
        outbox.opened(&plugin_id, &facts(&cut), 1, TurnKind::Message, None);
        for s in [&gone, &kept] {
            outbox.undoing(&plugin_id, facts(s), Undo::Chat { at: 7 });
        }
        let by = DeviceId::new();
        store.tombstone(gone.id, Tombstone { at: 7, by }).unwrap();

        let store = Arc::new(Mutex::new(store));
        let runtime = PluginRuntime::new(dir.path(), store, std::sync::Weak::new());
        runtime.recover_events();
        let waiting = runtime.outbox.with(&plugin_id, |m| m.waiting.clone());
        let chats: Vec<_> = waiting.iter().map(|e| e.chat.id.clone()).collect();
        assert_eq!(chats, [cut.id.to_string(), gone.id.to_string()]);
        assert_eq!(waiting[1].what, What::Deleted);
        let (hook, params) = runtime.told(&waiting[0]).unwrap();
        assert_eq!(hook, manifest::TURN_END);
        assert_eq!(params["outcome"], "interrupted");
        assert_eq!(params["user"], "paint the shed");
        assert_eq!(Some(waiting[0].at), last.at);
        // Nothing of it goes out before the daemon has settled.
        let due = runtime
            .outbox
            .with(&plugin_id, |m| m.due(Instant::now(), false).0);
        assert!(due.is_empty());
    }

    #[test]
    fn a_journal_stays_inside_its_folder() {
        let outbox = Outbox::new(Path::new("/data"));
        assert!(outbox.path("memory@openremote~project").is_some());
        for id in ["", "..", "a/b", "a\\b", "c:x", ".hidden", "a..b"] {
            assert_eq!(outbox.path(id), None, "{id}");
        }
    }
}
