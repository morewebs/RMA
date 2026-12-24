//! What RMA itself owes a chat: messages it must bring there however long it
//! takes (`supervisor/tell.rs`). The record says what became of each, so one
//! that never reached the App is brought again and one that did is not. Like
//! the rest of the ledger it keeps no text, only how to know it again.

use openremote_core::SessionId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Ledger;

/// How often a message is tried on an App that does not take it. After that
/// it waits in the queue for the user.
const TRIES: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Owed {
    /// The message's hash.
    text: String,
    /// Its App took it.
    pub arrived: bool,
    /// The user took it out of the queue.
    pub removed: bool,
    /// It has been put in the queue.
    pub waited: bool,
    /// How often it was tried in vain.
    pub tried: u32,
}

impl Owed {
    pub fn is(&self, text: &str) -> bool {
        self.text == hash(text)
    }

    /// It was tried often enough: only the user sends it on.
    pub fn given_up(&self) -> bool {
        self.tried >= TRIES
    }

    /// It says this now.
    pub fn says(&mut self, text: &str) {
        self.text = hash(text);
    }
}

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

impl Ledger {
    /// The message owed under `key`, noted as `text` when it is new.
    pub fn owe(&self, id: &SessionId, key: &str, text: &str) -> Owed {
        self.with(id, |chat| {
            let owed = chat.record.owed.entry(key.to_string());
            owed.or_insert_with(|| Owed {
                text: hash(text),
                ..Owed::default()
            })
            .clone()
        })
    }

    pub fn owed(&self, id: &SessionId, key: &str) -> Option<Owed> {
        self.with(id, |chat| chat.record.owed.get(key).cloned())
    }

    pub fn note_owed(&self, id: &SessionId, key: &str, f: impl FnOnce(&mut Owed)) {
        self.with(id, |chat| chat.record.owed.get_mut(key).map(f));
    }

    /// Nothing is owed under `key` any more.
    pub fn settled(&self, id: &SessionId, key: &str) {
        self.with(id, |chat| chat.record.owed.remove(key));
    }

    /// The chat's App took a message with these words.
    pub fn owed_arrived(&self, id: &SessionId, text: &str) {
        self.note_text(id, text, |owed| owed.arrived = true);
    }

    /// The user took a message with these words out of the queue.
    pub fn owed_removed(&self, id: &SessionId, text: &str) {
        self.note_text(id, text, |owed| owed.removed = true);
    }

    fn note_text(&self, id: &SessionId, text: &str, f: impl Fn(&mut Owed)) {
        self.with(id, |chat| {
            // Most chats are owed nothing: no hash is made for them.
            if !chat.record.owed.is_empty() {
                let text = hash(text);
                let same = chat.record.owed.values_mut().filter(|o| o.text == text);
                same.for_each(f);
            }
        });
    }

    /// Whether this is a message RMA owed the chat that has lost its point
    /// while it waited.
    pub fn is_pointless(&self, id: &SessionId, text: &str) -> bool {
        let keys: Vec<String> = self.with(id, |chat| {
            if chat.record.owed.is_empty() {
                return Vec::new();
            }
            let text = hash(text);
            let owed = chat.record.owed.iter();
            owed.filter(|(_, o)| !o.arrived && o.text == text)
                .map(|(key, _)| key.clone())
                .collect()
        });
        let Some(sources) = self.sources.get().filter(|_| !keys.is_empty()) else {
            return false;
        };
        !keys.iter().any(|key| sources.still_owed(key, text))
    }

    /// Someone stopped the chat or its turn, or it goes on again. Unlike a
    /// stop because the daemon leaves or starts the App anew, this is a wish:
    /// RMA does not start the chat again by itself.
    pub fn set_stopped(&self, id: &SessionId, stopped: bool) {
        self.with(id, |chat| chat.record.stopped = stopped);
    }

    pub fn is_stopped(&self, id: &SessionId) -> bool {
        self.with(id, |chat| chat.record.stopped)
    }
}
