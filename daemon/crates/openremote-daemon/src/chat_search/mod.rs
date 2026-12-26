//! Search over what was said in the chats on this computer.
//!
//! A chat's log is mostly tool output, so searching the logs themselves reads
//! gigabytes to find a sentence. The words of the messages are kept in memory
//! instead, folded for comparison (`words`), and a log is read again only from
//! where it was left. Nothing is written to disk, and the words are dropped
//! when nobody has searched for a while.
//!
//! The first search after a start reads every log once. It answers in time
//! with what it has, the newest chats first, and says that there is more; the
//! same question asked again goes on from there.

mod words;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use openremote_core::{MessageRole, SessionId};
use serde::Deserialize;

pub use words::{Query, fold};

/// How long the words stay in memory after the last search.
pub const IDLE: Duration = Duration::from_secs(600);
/// The most words kept, in bytes. The oldest chats past it are not searched.
const ROOM: usize = if cfg!(any(target_os = "android", target_os = "ios")) {
    48 * 1024 * 1024
} else {
    256 * 1024 * 1024
};
const THREADS: usize = 6;
/// Results from one chat in a typed search, so a chat about one thing leaves
/// room for others.
pub const PER_CHAT: usize = 3;
/// An event's kind comes before anything of its own, within these bytes.
const HEAD: usize = 320;
const MESSAGE: &[u8] = b"\"type\":\"message.added\"";

/// A chat to search, and what tells whether its log has changed.
#[derive(Clone, Debug)]
pub struct Place {
    pub id: SessionId,
    pub log: PathBuf,
    /// How many events it holds.
    pub head: u64,
    /// How often it was rewound: a rewind takes events off the end.
    pub rewinds: u64,
}

struct Chat {
    head: u64,
    rewinds: u64,
    /// How much of the log is read.
    read: u64,
    said: Vec<Arc<Said>>,
    bytes: usize,
    /// Its words are not here: no room for them, or its log can't be read.
    left_out: bool,
}

/// One message: its folded words, and where the log has it as it was written.
struct Said {
    id: Box<str>,
    at: Option<i64>,
    words: Box<str>,
    from: u64,
    len: usize,
}

/// A message as the log has it.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(default)]
    at: Option<i64>,
    #[serde(borrow)]
    message: Written<'a>,
}

#[derive(Deserialize)]
struct Written<'a> {
    #[serde(borrow)]
    id: Cow<'a, str>,
    role: MessageRole,
    #[serde(borrow)]
    text: Cow<'a, str>,
}

impl Written<'_> {
    /// What the person or the App said, on one line. What RMA put around a
    /// person's words for the App is neither found nor shown.
    fn plain(&self) -> String {
        words::plain(match self.role {
            MessageRole::User => crate::ledger::own_words(&self.text),
            MessageRole::Assistant => &self.text,
        })
    }
}

/// A message that matches.
#[derive(Clone, Debug)]
pub struct Hit {
    /// The chat, by its place in the list that was searched.
    pub place: usize,
    pub message: String,
    pub role: MessageRole,
    pub at: Option<i64>,
    /// 0 is the best (`Query::rank`).
    pub rank: u8,
    /// Plain and matched pieces in turn, the first one plain.
    pub excerpt: Vec<String>,
}

#[derive(Default)]
pub struct Found {
    /// The best first, and among equals the newest.
    pub hits: Vec<Hit>,
    /// Every message that matches, shown or not.
    pub count: usize,
}

/// What a reading left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unread {
    /// Chats that are still to be read: ask again.
    pub waiting: usize,
    /// Chats that will not be searched.
    pub left_out: usize,
}

#[derive(Default)]
struct Kept {
    chats: HashMap<SessionId, Arc<Chat>>,
    bytes: usize,
    used: Option<Instant>,
}

#[derive(Default)]
pub struct ChatSearch {
    kept: Mutex<Kept>,
    /// One reading at a time: a second would read the same logs.
    reading: Mutex<()>,
}

struct Match {
    place: usize,
    rank: u8,
    at: i64,
    said: Arc<Said>,
}

impl ChatSearch {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read what is new in `places`, in their order, until `until`. It always
    /// gets somewhere, so asking again ends.
    pub fn read(&self, places: &[Place], until: Instant) -> Unread {
        let turn = loop {
            match self.reading.try_lock() {
                Ok(turn) => break Some(turn),
                Err(TryLockError::Poisoned(turn)) => break Some(turn.into_inner()),
                Err(TryLockError::WouldBlock) if Instant::now() >= until => break None,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        if turn.is_some() {
            let stale: Vec<(&Place, Option<Arc<Chat>>)> = {
                let mut kept = self.kept();
                kept.used = Some(Instant::now());
                places
                    .iter()
                    .filter(|place| !kept.has(place))
                    .map(|place| (place, kept.chats.get(&place.id).cloned()))
                    .collect()
            };
            let next = AtomicUsize::new(0);
            let work = || {
                while let Some((place, before)) = stale.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let chat = read_chat(place, before.as_deref());
                    self.kept().put(place.id, chat);
                    if Instant::now() >= until {
                        break;
                    }
                }
            };
            std::thread::scope(|scope| {
                for _ in 1..threads(stale.len()) {
                    scope.spawn(work);
                }
                work();
            });
        }
        drop(turn);
        let kept = self.kept();
        let mut unread = Unread::default();
        for place in places {
            if !kept.has(place) {
                unread.waiting += 1;
            } else if kept.chats[&place.id].left_out {
                unread.left_out += 1;
            }
        }
        unread
    }

    /// The best `limit` messages for `query` in what is read of `places`, at
    /// most `per_chat` from one chat.
    pub fn find(&self, places: &[Place], query: &Query, limit: usize, per_chat: usize) -> Found {
        let chats: Vec<(usize, Arc<Chat>)> = {
            let mut kept = self.kept();
            kept.used = Some(Instant::now());
            let chat =
                |(at, place): (usize, &Place)| Some((at, kept.chats.get(&place.id)?.clone()));
            places.iter().enumerate().filter_map(chat).collect()
        };
        let next = AtomicUsize::new(0);
        let work = || {
            let mut best: Vec<Match> = Vec::new();
            let mut count = 0;
            while let Some((place, chat)) = chats.get(next.fetch_add(1, Ordering::Relaxed)) {
                let mut here: Vec<Match> = chat
                    .said
                    .iter()
                    .filter_map(|said| {
                        Some(Match {
                            place: *place,
                            rank: query.rank(&said.words)?,
                            at: said.at.unwrap_or(0),
                            said: Arc::clone(said),
                        })
                    })
                    .collect();
                count += here.len();
                here.sort_by_key(Match::order);
                here.truncate(per_chat);
                best.append(&mut here);
            }
            (best, count)
        };
        let (mut best, count) = std::thread::scope(|scope| {
            let others: Vec<_> = (1..threads(chats.len()))
                .map(|_| scope.spawn(work))
                .collect();
            let (mut best, mut count) = work();
            for other in others {
                if let Ok((mut more, found)) = other.join() {
                    best.append(&mut more);
                    count += found;
                }
            }
            (best, count)
        });
        best.sort_by_key(Match::order);
        best.truncate(limit);
        let hits = best
            .iter()
            .filter_map(|found| found.shown(&places[found.place].log, query))
            .collect();
        Found { hits, count }
    }

    /// Forget the chats that are no longer on this computer.
    pub fn keep_only(&self, here: &HashSet<SessionId>) {
        let mut kept = self.kept();
        kept.chats.retain(|id, _| here.contains(id));
        kept.bytes = kept.chats.values().map(|chat| chat.bytes).sum();
    }

    /// Give the memory back when nobody has searched for `IDLE`.
    pub fn rest(&self) {
        let mut kept = self.kept();
        if kept.used.is_some_and(|used| used.elapsed() >= IDLE) {
            *kept = Kept::default();
        }
    }
}

impl Kept {
    /// Whether everything in the chat's log so far is here.
    fn has(&self, place: &Place) -> bool {
        self.chats
            .get(&place.id)
            .is_some_and(|chat| chat.head >= place.head && chat.rewinds == place.rewinds)
    }

    fn put(&mut self, id: SessionId, mut chat: Chat) {
        self.bytes -= self.chats.remove(&id).map_or(0, |before| before.bytes);
        if self.bytes + chat.bytes > ROOM {
            chat = Chat {
                read: 0,
                said: Vec::new(),
                bytes: 0,
                left_out: true,
                ..chat
            };
        }
        self.bytes += chat.bytes;
        self.chats.insert(id, Arc::new(chat));
    }
}

impl Match {
    fn order(&self) -> (u8, std::cmp::Reverse<i64>, usize) {
        (self.rank, std::cmp::Reverse(self.at), self.place)
    }

    /// The message as it was written, cut to the words around the match. None
    /// when the log no longer has it there.
    fn shown(&self, log: &Path, query: &Query) -> Option<Hit> {
        let mut log = File::open(log).ok()?;
        log.seek(SeekFrom::Start(self.said.from)).ok()?;
        let mut line = vec![0; self.said.len];
        log.read_exact(&mut line).ok()?;
        let line: Line = serde_json::from_slice(&line).ok()?;
        if *line.message.id != *self.said.id {
            return None;
        }
        Some(Hit {
            place: self.place,
            message: self.said.id.to_string(),
            role: line.message.role,
            at: self.said.at,
            rank: self.rank,
            excerpt: query.excerpt(&line.message.plain()),
        })
    }
}

fn threads(tasks: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    cores.min(THREADS).min(tasks).max(1)
}

/// The chat's messages: those `before` had, and what its log has after them.
fn read_chat(place: &Place, before: Option<&Chat>) -> Chat {
    let mut chat = Chat {
        head: place.head,
        rewinds: place.rewinds,
        read: 0,
        said: Vec::new(),
        bytes: 0,
        left_out: false,
    };
    if let Err(err) = read_log(&place.log, before, &mut chat) {
        // A chat nobody has written in has no log.
        chat.left_out = err.kind() != ErrorKind::NotFound;
        chat.said.clear();
        chat.bytes = 0;
        chat.read = 0;
    }
    chat
}

fn read_log(path: &Path, before: Option<&Chat>, chat: &mut Chat) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let goes_on =
        |before: &&Chat| before.rewinds == chat.rewinds && before.read <= len && !before.left_out;
    if let Some(before) = before.filter(goes_on) {
        file.seek(SeekFrom::Start(before.read))?;
        chat.read = before.read;
        chat.said = before.said.clone();
        chat.bytes = before.bytes;
    }
    let mut log = BufReader::with_capacity(256 * 1024, file);
    let mut line = Vec::new();
    loop {
        line.clear();
        let len = log.read_until(b'\n', &mut line)?;
        // Half a line is one that is still being written.
        if line.last() != Some(&b'\n') {
            return Ok(());
        }
        let from = chat.read;
        chat.read += len as u64;
        let head = &line[..len.min(HEAD)];
        if !head.windows(MESSAGE.len()).any(|kind| kind == MESSAGE) {
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Line>(&line) else {
            continue;
        };
        let words = fold(&event.message.plain());
        if words.is_empty() {
            continue;
        }
        chat.bytes += words.len() + event.message.id.len() + size_of::<Said>();
        chat.said.push(Arc::new(Said {
            id: event.message.id.into(),
            at: event.at,
            words: words.into(),
            from,
            len,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    struct Chats {
        dir: tempfile::TempDir,
        places: Vec<Place>,
        search: ChatSearch,
    }

    impl Chats {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
                places: Vec::new(),
                search: ChatSearch::default(),
            }
        }

        fn add(&mut self) -> usize {
            let id = SessionId::new();
            let log = self.dir.path().join(id.to_string());
            self.places.push(Place {
                id,
                log,
                head: 0,
                rewinds: 0,
            });
            self.places.len() - 1
        }

        fn write(&mut self, chat: usize, event: &serde_json::Value) {
            let place = &mut self.places[chat];
            place.head += 1;
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&place.log)
                .unwrap();
            writeln!(log, "{event}").unwrap();
        }

        fn say(&mut self, chat: usize, at: i64, role: &str, text: &str) {
            let id = format!("m{}", self.places[chat].head);
            let session = self.places[chat].id;
            // As the store writes it: the kind ahead of the message.
            let line = format!(
                r#"{{"seq":1,"session_id":"{session}","at":{at},"type":"message.added","message":{}}}"#,
                json!({ "id": id, "turn": 1, "role": role, "text": text })
            );
            let place = &mut self.places[chat];
            place.head += 1;
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&place.log)
                .unwrap();
            writeln!(log, "{line}").unwrap();
        }

        fn find(&self, typed: &str) -> Found {
            let soon = Instant::now() + Duration::from_secs(20);
            assert_eq!(self.search.read(&self.places, soon).waiting, 0);
            self.search
                .find(&self.places, &Query::new(typed).unwrap(), 10, PER_CHAT)
        }

        fn messages(&self, typed: &str) -> Vec<(usize, String)> {
            let hits = self.find(typed).hits;
            hits.into_iter()
                .map(|hit| (hit.place, hit.message))
                .collect()
        }
    }

    #[test]
    fn the_best_match_comes_first_and_then_the_newest() {
        let mut chats = Chats::new();
        let (a, b) = (chats.add(), chats.add());
        chats.add(); // Nobody has written in this one.
        chats.say(a, 30, "assistant", "Barefoot");
        chats.say(a, 10, "user", "On foot");
        chats.say(b, 20, "user", "By foot");
        chats.say(b, 40, "assistant", "The footer");
        chats.write(b, &json!({ "type": "tool.result", "output": "foot" }));
        let place = |chat, id: &str| (chat, id.to_string());
        assert_eq!(
            chats.messages("foot"),
            [
                place(b, "m0"),
                place(a, "m1"),
                place(b, "m1"),
                place(a, "m0")
            ]
        );
        assert_eq!(chats.find("foot").count, 4);
    }

    #[test]
    fn a_chat_that_goes_on_is_read_from_where_it_was_left() {
        let mut chats = Chats::new();
        let chat = chats.add();
        chats.say(chat, 1, "user", "The first word");
        assert_eq!(chats.messages("word").len(), 1);
        chats.say(chat, 2, "assistant", "Another word");
        assert_eq!(chats.messages("word").len(), 2);
        // A rewind takes the end off and goes on differently.
        let log = std::fs::read_to_string(&chats.places[chat].log).unwrap();
        let kept = log.lines().next().unwrap();
        std::fs::write(&chats.places[chat].log, format!("{kept}\n")).unwrap();
        chats.places[chat].rewinds += 1;
        chats.places[chat].head = 1;
        chats.say(chat, 3, "user", "Something else");
        assert!(chats.messages("another").is_empty());
        assert_eq!(chats.messages("something").len(), 1);
        // The chat is deleted.
        chats.search.keep_only(&HashSet::new());
        assert_eq!(chats.search.kept().bytes, 0);
    }

    #[test]
    fn what_rma_added_for_the_app_is_not_found() {
        let mut chats = Chats::new();
        let chat = chats.add();
        chats.say(
            chat,
            1,
            "user",
            "<rma-bot-brief>\n# Bot Brief: Scout (@scout)\nBe kind.\n</rma-bot-brief>\n\nFix the map",
        );
        assert!(chats.messages("brief").is_empty());
        let hits = chats.find("map").hits;
        assert_eq!(hits[0].excerpt, ["Fix the ", "map", ""]);
    }

    #[test]
    fn a_search_that_runs_out_of_time_goes_on_when_asked_again() {
        let mut chats = Chats::new();
        for _ in 0..40 {
            let chat = chats.add();
            chats.say(chat, 1, "user", "A word");
        }
        let now = Instant::now();
        let mut waiting = 40;
        while waiting > 0 {
            let left = chats.search.read(&chats.places, now).waiting;
            assert!(left < waiting, "it gets somewhere every time");
            waiting = left;
        }
        assert_eq!(chats.find("word").count, 40);
    }
}
