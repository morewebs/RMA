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
use serde_json::Value;

use crate::supervisor::lock_recovering;

mod history;
mod parts;
mod record;
pub mod routes;

pub use parts::{Due, Kind, Part, inside};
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
    /// is wanted. None when there is nothing new to say.
    fn fresh(&self, id: &SessionId, kind: &Kind, told: Option<&Value>) -> Option<Fresh>;
}

/// What the App of a message can take.
#[derive(Clone, Copy)]
pub struct Takes {
    /// Its agent has RMA's tools, which the tabs note is about.
    pub tools: bool,
    /// The prompt goes on its command line.
    pub argv: bool,
}

/// A message as its App receives it, and what to remember once it has.
pub struct Outgoing {
    pub text: String,
    /// It took the chat's waiting history with it.
    pub carried: bool,
    parts: Vec<Part>,
}

/// A plugin that is to open a chat's conversation, and why.
pub struct Opening {
    pub reason: Reason,
    pub due: Due,
}

struct Chat {
    record: Record,
    /// The record is on disk. A chat whose folder is gone since was deleted.
    saved: bool,
    /// A tool's result is being given the opening words now: its neighbours,
    /// which end at the same moment, go without.
    claimed: bool,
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
    /// returns.
    fn with<T>(&self, id: &SessionId, f: impl FnOnce(&mut Chat) -> T) -> T {
        let file = self.file(id);
        let mut chats = lock_recovering(&self.chats);
        if chats.get(id).is_some_and(|c| c.saved) && !file.exists() {
            chats.remove(id);
        }
        let chat = chats.entry(*id).or_insert_with(|| load(&file));
        let before = chat.record.clone();
        let out = f(chat);
        if chat.record != before {
            chat.saved = save(&file, &chat.record);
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
        let command = words.trim_start();
        if origin.is_none() && command.starts_with('/') {
            if command.split_whitespace().next() == Some("/clear") {
                let old = self.session(id).and_then(|s| s.harness_session_ref);
                self.with(id, |chat| chat.record.cleared(old));
            }
            return Outgoing {
                text: words.to_string(),
                carried: false,
                parts: Vec::new(),
            };
        }
        let mut parts = Vec::new();
        parts.extend(self.source(id, Kind::BotBrief));
        let brief = parts.first().map_or(0, |brief: &Part| brief.text.len());
        let history = self.history(id, history::room(takes.argv, brief));
        let carried = history.is_some();
        parts.extend(history);
        parts.extend(origin.map(|o| Part::once(Kind::OriginLine, origin_line(o))));
        if takes.tools {
            parts.extend(self.source(id, Kind::BrowserTabs));
        }
        parts.extend(context);
        Outgoing {
            text: parts::assemble(words, &parts),
            carried,
            parts,
        }
    }

    /// The message reached its App: the agent has been told its parts. One
    /// that did not is simply dropped, and its parts are still due.
    pub fn delivered(&self, id: &SessionId, sent: Outgoing) {
        self.settle(id, &sent.parts, true);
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

    fn source(&self, id: &SessionId, kind: Kind) -> Option<Part> {
        let sources = self.sources.get()?;
        let session = self.session(id)?;
        let key = kind.key();
        let (told, compactions) = self.with(id, |chat| {
            let record = &chat.record;
            let due = record.due(&key, session.harness_session_ref.as_deref(), false);
            let told = record.mark(&key).filter(|_| due.is_none()).cloned();
            (told, record.compactions)
        });
        let fresh = sources.fresh(id, &kind, told.as_ref())?;
        let due = Due {
            compactions,
            mark: fresh.mark,
        };
        Some(Part::kept(kind, fresh.text, due))
    }

    /// The history waiting to be carried, if any (`carry_transcript`).
    fn history(&self, id: &SessionId, limit: usize) -> Option<Part> {
        let (session, events) = {
            let store = lock_recovering(&self.store);
            let session = store.session(id).ok()?.clone();
            let before = session.carry_transcript?;
            let mut events = store.events_after(id, None).unwrap_or_default();
            events.retain(|event| event.seq < before);
            (session, events)
        };
        let text = history::carried(&session, &events, limit);
        Some(Part::once(Kind::CarriedHistory, text))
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
        self.with(id, |chat| chat.record.began(conversation));
    }

    /// The chat goes on in a new conversation of its App's.
    pub fn started_over(&self, id: &SessionId) {
        let old = self.session(id).and_then(|s| s.harness_session_ref);
        self.with(id, |chat| chat.record.started_over(old));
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
        claimed: false,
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
    format!("[Message from agent \"{title}\", not from the user]")
}

#[cfg(test)]
mod tests;
