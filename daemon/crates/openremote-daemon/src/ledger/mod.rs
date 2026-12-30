//! The ledger: the one owner of what RMA adds to a chat's messages.
//!
//! It holds the parts and their order (`parts.rs`), the history a fresh
//! conversation is handed (`history.rs`), and what each chat's agent has been
//! told and how much that was (`record.rs`), on disk beside the chat's own
//! events. A part the conversation keeps is told once: again only when it
//! changed, the conversation started over, or the App shortened it. It counts
//! as told only when the message carrying it reached the App, so whatever
//! goes wrong costs a repeat, never a silence.
//!
//! The record is this device's alone. It is never synced, and it goes with
//! the chat because it lives in the chat's folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use openremote_core::store::session_dir;
use openremote_core::{Origin, Session, SessionId, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::supervisor::lock_recovering;

mod history;
mod owed;
mod parts;
mod record;
pub mod routes;

pub use owed::Owed;
pub use parts::{Due, Kind, Part, SERVER_SETUP, briefed_bot, inside, own_words, tags};
pub use record::Reason;
use record::Record;

/// The room plugins' context has in one message, in characters; less for an
/// App that takes its prompt on the command line.
const CONTEXT: usize = 8_000;
const CONTEXT_ARGV: usize = 4_000;

/// The characters plugins may add to one message.
pub fn context_room(argv: bool) -> usize {
    if argv { CONTEXT_ARGV } else { CONTEXT }
}

/// What a part says now, and how to know it again.
pub struct Fresh {
    pub text: String,
    pub mark: Value,
}

/// Whoever writes the parts that depend on the rest of the app: the bot brief
/// and the open tabs.
pub trait Sources: Send + Sync {
    /// The part for a chat's next message. `told` is the mark of what the
    /// conversation already has, or None when it has nothing: then all of it
    /// is wanted. `tools`: the chat's agent has RMA's tools. None when there
    /// is nothing new to say.
    fn fresh(
        &self,
        id: &SessionId,
        kind: &Kind,
        told: Option<&Value>,
        tools: bool,
    ) -> Option<Fresh>;

    /// A part this wrote reached the chat's agent.
    fn delivered(&self, _id: &SessionId, _kind: &Kind, _mark: &Value) {}

    /// The message with a part this wrote did not reach the chat's agent.
    fn undelivered(&self, _id: &SessionId, _kind: &Kind) {}

    /// Whether the message RMA owes a chat under this key still says this.
    fn still_owed(&self, _key: &str, _text: &str) -> bool {
        true
    }
}

/// How far a chat's conversation has come without its agent losing any of it.
/// What was said in one stretch is not known in the next: the conversation
/// started over, or the App shortened it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stretch {
    pub starts: u64,
    pub compactions: u64,
    /// The App's name for the conversation; None until it gave one.
    pub conversation: Option<String>,
}

impl Stretch {
    /// Whether what was said in this one is still known in `now`.
    pub fn goes_on_in(&self, now: &Self) -> bool {
        let same_name = match (&self.conversation, &now.conversation) {
            (Some(then), Some(now)) => then == now,
            _ => true,
        };
        same_name && (self.starts, self.compactions) == (now.starts, now.compactions)
    }
}

/// What the App of a message can take.
#[derive(Clone, Copy)]
pub struct Takes {
    /// Its agent has RMA's tools, which the brief and the tabs note name.
    pub tools: bool,
    /// The prompt goes on its command line.
    pub argv: bool,
}

/// A message as its App receives it, and what to remember once it has.
pub struct Outgoing {
    pub text: String,
    /// The chat's waiting history it took with it (`carry_transcript`).
    carried: Option<u64>,
    /// How often the conversation had started over when it was written.
    starts: u64,
    parts: Vec<Part>,
    /// Tells the parts' writers when the message goes no further.
    on_its_way: OnItsWay,
}

/// The parts of a message whose writers wait to hear whether it arrived. One
/// that is dropped before it did tells them so, however it came to that.
#[derive(Default)]
struct OnItsWay(Option<(Arc<dyn Sources>, SessionId, Vec<Kind>)>);

impl Drop for OnItsWay {
    fn drop(&mut self) {
        if let Some((sources, id, kinds)) = self.0.take() {
            for kind in &kinds {
                sources.undelivered(&id, kind);
            }
        }
    }
}

impl Outgoing {
    /// Whether the chat's waiting history goes with it.
    pub fn carries(&self) -> bool {
        self.carried.is_some()
    }
}

/// A plugin that is to open a chat's conversation, and why.
pub struct Opening {
    pub reason: Reason,
    pub due: Due,
}

#[derive(Default)]
struct Chat {
    record: Record,
    /// The record is on disk. A chat whose folder is gone since was deleted.
    saved: bool,
    /// A tool's result is being given the opening words now: its neighbours,
    /// which end at the same moment, go without.
    claimed: bool,
    /// The history (`carry_transcript`) the App has been sent for a
    /// conversation it has not named yet.
    unnamed_carry: Option<u64>,
}

pub struct Ledger {
    store: Arc<Mutex<Store>>,
    dir: PathBuf,
    sources: OnceLock<Arc<dyn Sources>>,
    /// Lock order: this one, then the store. The store never calls back.
    chats: Mutex<HashMap<SessionId, Chat>>,
}

/// Holds a chat's opening words for one tool result, however that call ends.
pub struct Claim(Arc<Ledger>, SessionId);

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.with(&self.1, |chat| chat.claimed = false);
    }
}

impl Ledger {
    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        let dir = lock_recovering(&store).dir().to_path_buf();
        Self {
            store,
            dir,
            sources: OnceLock::new(),
            chats: Mutex::default(),
        }
    }

    /// Who writes the bot brief and the tabs note, from here on.
    pub fn set_sources(&self, sources: Arc<dyn Sources>) {
        let _ = self.sources.set(sources);
    }

    fn session(&self, id: &SessionId) -> Option<Session> {
        lock_recovering(&self.store).session(id).ok().cloned()
    }

    fn file(&self, id: &SessionId) -> PathBuf {
        session_dir(&self.dir, id).join("ledger.json")
    }

    /// Read or change one chat's record; a change is written before this
    /// returns. A deleted chat has none: what still comes for it is dropped.
    fn with<T>(&self, id: &SessionId, f: impl FnOnce(&mut Chat) -> T) -> T {
        let file = self.file(id);
        let mut chats = lock_recovering(&self.chats);
        if lock_recovering(&self.store).session(id).is_err() {
            chats.remove(id);
            return f(&mut Chat::default());
        }
        if chats.get(id).is_some_and(|c| c.saved) && !file.exists() {
            chats.remove(id);
        }
        let chat = chats.entry(*id).or_insert_with(|| load(&file));
        let before = chat.record.clone();
        let out = f(chat);
        if chat.record != before {
            // Under the store's lock, so the chat's folder is not being
            // deleted meanwhile.
            let store = lock_recovering(&self.store);
            chat.saved = store.session(id).is_ok() && save(&file, &chat.record);
        }
        out
    }

    /// The message `words` becomes for its App: what the chat's agent has
    /// not been told, in order, around the words. `context` is what plugins
    /// add. The text is the App's alone, never stored or shown.
    ///
    /// The user's own `/` command goes as it is, so nothing becomes its
    /// arguments; `/clear` starts the conversation over. An agent's message
    /// is never a command: its line comes first.
    pub fn compose(
        &self,
        id: &SessionId,
        words: &str,
        origin: Option<&Origin>,
        takes: Takes,
        context: Vec<Part>,
    ) -> Outgoing {
        let starts = self.with(id, |chat| chat.record.starts);
        let command = words.trim_start();
        if origin.is_none() && command.starts_with('/') {
            if command.split_whitespace().next() == Some("/clear") {
                let old = self.session(id).and_then(|s| s.harness_session_ref);
                self.with(id, |chat| chat.record.cleared(old));
            }
            return Outgoing {
                text: words.to_string(),
                carried: None,
                starts,
                parts: Vec::new(),
                on_its_way: OnItsWay::default(),
            };
        }
        let mut parts = Vec::new();
        parts.extend(self.source(id, Kind::BotBrief, takes));
        // They come with a brief, not in the middle of other work.
        if !parts.is_empty() {
            parts.extend(self.source(id, Kind::BotAnswers, takes));
        }
        let brief = parts.iter().map(|part: &Part| part.text.len()).sum();
        let history = self.history(id, history::room(takes.argv, brief));
        let carried = history.as_ref().map(|(from, _)| *from);
        parts.extend(history.map(|(_, part)| part));
        parts.extend(origin.map(|o| Part::once(Kind::OriginLine, origin_line(o))));
        if takes.tools {
            parts.extend(self.source(id, Kind::BrowserTabs, takes));
            parts.extend(self.source(id, Kind::ServerSetup, takes));
        }
        parts.extend(context);
        let written = parts.iter().filter(|part| part.due.is_some());
        let written: Vec<Kind> = written.map(|part| part.kind.clone()).collect();
        let sources = self.sources.get().map(Arc::clone);
        Outgoing {
            on_its_way: OnItsWay(sources.map(|sources| (sources, *id, written))),
            text: parts::assemble(words, &parts),
            carried,
            starts,
            parts,
        }
    }

    /// The message reached its App: the agent has been told its parts. One
    /// that did not is simply dropped, and its parts are still due. Whether
    /// the chat's waiting history went with it, and is spent.
    pub fn delivered(&self, id: &SessionId, mut sent: Outgoing) -> bool {
        self.settle(id, &sent.parts, true);
        sent.on_its_way.0 = None;
        if let Some(sources) = self.sources.get() {
            for part in &sent.parts {
                if let Some(due) = &part.due {
                    sources.delivered(id, &part.kind, &due.mark);
                }
            }
        }
        self.with(id, |chat| {
            let carried = sent.carried.filter(|_| sent.starts == chat.record.starts);
            chat.unnamed_carry = carried.or(chat.unnamed_carry);
            carried.is_some()
        })
    }

    /// A turn ended badly and its App never named a conversation: there is
    /// none for the next message to go on in, so that one is told everything.
    /// Returns the history (`carry_transcript`) lost with it.
    pub fn never_began(&self, id: &SessionId) -> Option<u64> {
        self.with(id, |chat| {
            chat.record.started_over(None);
            chat.unnamed_carry.take()
        })
    }

    /// These parts went to the agent beside a tool's result.
    pub fn beside_a_result(&self, id: &SessionId, parts: &[Part]) {
        self.settle(id, parts, false);
    }

    fn settle(&self, id: &SessionId, parts: &[Part], message: bool) {
        self.with(id, |chat| {
            // Read under the lock, so a name the App says now is not missed:
            // it is in the store already, or `began` brings it.
            let conversation = self.session(id).and_then(|s| s.harness_session_ref);
            chat.record.settle(parts, conversation.as_deref(), message);
        });
    }

    fn source(&self, id: &SessionId, kind: Kind, takes: Takes) -> Option<Part> {
        let sources = self.sources.get()?;
        let session = self.session(id)?;
        let key = kind.key();
        let (told, compactions, starts) = self.with(id, |chat| {
            let record = &chat.record;
            let due = record.due(&key, session.harness_session_ref.as_deref(), false);
            let told = record.mark(&key).filter(|_| due.is_none()).cloned();
            (told, record.compactions, record.starts)
        });
        let fresh = sources.fresh(id, &kind, told.as_ref(), takes.tools)?;
        let due = Due {
            compactions,
            starts,
            mark: fresh.mark,
        };
        Some(Part::kept(kind, fresh.text, due))
    }

    /// The history waiting to be carried, if any, and its `carry_transcript`.
    fn history(&self, id: &SessionId, limit: usize) -> Option<(u64, Part)> {
        let (before, session, events) = {
            let store = lock_recovering(&self.store);
            let session = store.session(id).ok()?.clone();
            let before = session.carry_transcript?;
            let mut events = store.events_after(id, None).unwrap_or_default();
            events.retain(|event| event.seq < before);
            (before, session, events)
        };
        let text = history::carried(&session, &events, limit);
        Some((before, Part::once(Kind::CarriedHistory, text)))
    }

    /// Why a plugin is to open this chat's conversation, or None when the
    /// conversation has its opening words.
    pub fn opening(&self, id: &SessionId, plugin: &str) -> Option<Opening> {
        let session = self.session(id)?;
        let key = Kind::PluginOpening(plugin.into()).key();
        self.with(id, |chat| {
            let conversation = session.harness_session_ref.as_deref();
            let reason = chat
                .record
                .due(&key, conversation, session.next_turn <= 1)?;
            Some(Opening {
                reason,
                due: Due {
                    compactions: chat.record.compactions,
                    starts: chat.record.starts,
                    mark: Value::Null,
                },
            })
        })
    }

    /// The right to put opening words beside one tool result, unless another
    /// result has it.
    pub fn claim(self: &Arc<Self>, id: &SessionId) -> Option<Claim> {
        self.with(id, |chat| !std::mem::replace(&mut chat.claimed, true))
            .then(|| Claim(Arc::clone(self), *id))
    }

    /// The App has shortened the conversation.
    pub fn compacted(&self, id: &SessionId) {
        self.with(id, |chat| chat.record.compacted());
    }

    /// The App named the conversation the chat is in.
    pub fn began(&self, id: &SessionId, conversation: &str) {
        self.with(id, |chat| {
            chat.record.began(conversation);
            chat.unnamed_carry = None;
        });
    }

    /// The chat goes on in a new conversation of its App's.
    pub fn started_over(&self, id: &SessionId) {
        let old = self.session(id).and_then(|s| s.harness_session_ref);
        self.with(id, |chat| {
            chat.record.started_over(old);
            chat.unnamed_carry = None;
        });
    }

    /// Whether one of these chats is, or once was, in this conversation of its
    /// App's.
    pub fn had(&self, ids: &[SessionId], conversation: &str) -> bool {
        ids.iter()
            .any(|id| self.with(id, |chat| chat.record.had(conversation)))
    }

    /// The stretch of its conversation the chat is in.
    pub fn stretch(&self, id: &SessionId) -> Stretch {
        self.with(id, |chat| chat.record.stretch())
    }

    /// The chat is gone.
    pub fn forget(&self, id: &SessionId) {
        lock_recovering(&self.chats).remove(id);
        let _ = std::fs::remove_file(self.file(id));
    }

    /// RMA's tool list as this chat's App was just sent it, in characters.
    pub fn note_tool_list(&self, id: &SessionId, chars: usize) {
        self.with(id, |chat| chat.record.sizes.tool_list = chars as u64);
    }

    /// One of RMA's tools answered this chat's agent with this many
    /// characters.
    pub fn note_tool_result(&self, id: &SessionId, chars: usize) {
        self.with(id, |chat| chat.record.tool_result(chars as u64));
    }

    /// How much RMA has added to the chat: characters and part names.
    pub fn sizes(&self, id: &SessionId) -> Value {
        self.with(id, |chat| chat.record.sizes.view())
    }
}

/// The record on disk. One that cannot be read says nothing was told.
fn load(file: &Path) -> Chat {
    let read = std::fs::read(file);
    let record = match &read {
        Ok(bytes) => serde_json::from_slice(bytes).unwrap_or_else(|e| {
            eprintln!(
                "warning: {} can't be read ({e}); the chat is told everything again",
                file.display()
            );
            Record::default()
        }),
        Err(_) => Record::default(),
    };
    Chat {
        record,
        saved: read.is_ok(),
        ..Chat::default()
    }
}

/// Whether the record is on disk now. A chat without a folder (deleted, or
/// not written yet) keeps it in memory only.
fn save(file: &Path, record: &Record) -> bool {
    if !file.parent().is_some_and(Path::is_dir) {
        return false;
    }
    let written = serde_json::to_vec(record)
        .map_err(std::io::Error::other)
        .and_then(|bytes| openremote_core::fsx::write_private(file, &bytes));
    if let Err(e) = written {
        eprintln!("warning: {} can't be written: {e}", file.display());
        // An old record could say the agent was told what it since lost.
        let _ = std::fs::remove_file(file);
        return false;
    }
    true
}

/// What an App reads ahead of a message another agent sent: who it is from,
/// and that it is not the user - a lead or a worker never takes an agent's
/// words for the user's.
fn origin_line(origin: &Origin) -> String {
    let title = origin.title.replace('"', "'").replace(['\n', '\r'], " ");
    format!("{}{title}{}", parts::FROM_AGENT, parts::NOT_THE_USER)
}

#[cfg(test)]
pub(crate) mod tests;
