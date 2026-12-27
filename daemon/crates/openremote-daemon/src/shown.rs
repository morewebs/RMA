//! What a chat's agent asked to show, held between the tool's answer and the
//! App reporting that answer. The App tells the daemon only the tool's words,
//! so the words carry a mark, and a card is drawn only when the mark is one
//! this daemon handed out for that very chat. Words that merely look like a
//! mark match nothing.

use std::collections::HashMap;
use std::sync::Mutex;

use openremote_core::{ImageRef, SessionId, Shown};

use crate::supervisor::lock_recovering;

#[derive(Default)]
pub struct Pending {
    waiting: Mutex<HashMap<SessionId, Vec<(String, Shown)>>>,
    /// The newest picture a tool of each chat answered with.
    pictures: Mutex<HashMap<SessionId, ImageRef>>,
}

impl Pending {
    /// More than any App has calls open at once: answers that never came.
    const KEPT: usize = 32;

    /// Hold `shown` for the result whose words will hold `mark`.
    fn hold(&self, chat: SessionId, mark: String, shown: Shown) {
        let mut all = lock_recovering(&self.waiting);
        let waiting = all.entry(chat).or_default();
        if waiting.len() >= Self::KEPT {
            waiting.remove(0);
        }
        waiting.push((mark, shown));
    }

    /// Hold `shown` under a new mark, to be put in the tool's answer.
    pub fn mark(&self, chat: SessionId, shown: Shown) -> String {
        let mark = format!("shown:{}", uuid::Uuid::new_v4().simple());
        self.hold(chat, mark.clone(), shown);
        mark
    }

    /// What the call behind this result showed, taken once.
    pub fn take(&self, chat: &SessionId, words: &str) -> Vec<Shown> {
        let mut all = lock_recovering(&self.waiting);
        let Some(waiting) = all.get_mut(chat) else {
            return Vec::new();
        };
        let taken = waiting
            .iter()
            .position(|(mark, _)| words.contains(mark.as_str()))
            .map(|at| waiting.remove(at).1);
        if waiting.is_empty() {
            all.remove(chat);
        }
        taken.into_iter().collect()
    }

    /// A chat that is gone shows nothing more.
    pub fn forget(&self, chat: &SessionId) {
        lock_recovering(&self.waiting).remove(chat);
        lock_recovering(&self.pictures).remove(chat);
    }

    pub fn note_picture(&self, chat: SessionId, picture: &ImageRef) {
        lock_recovering(&self.pictures).insert(chat, picture.clone());
    }

    pub fn last_picture(&self, chat: &SessionId) -> Option<ImageRef> {
        lock_recovering(&self.pictures).get(chat).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str) -> Shown {
        Shown::Link {
            url: url.into(),
            caption: None,
        }
    }

    #[test]
    fn only_a_mark_handed_out_for_this_chat_shows_anything_and_only_once() {
        let pending = Pending::default();
        let (chat, other) = (SessionId::new(), SessionId::new());
        let mark = pending.mark(chat, link("https://a.b"));
        let words = format!("[{{\"text\":\"Shown in the chat ({mark}).\"}}]");
        assert!(pending.take(&other, &words).is_empty());
        assert!(pending.take(&chat, "shown:0123456789abcdef").is_empty());
        assert_eq!(pending.take(&chat, &words), [link("https://a.b")]);
        assert!(pending.take(&chat, &words).is_empty());
    }

    #[test]
    fn answers_that_arrive_out_of_order_keep_their_own_cards() {
        let pending = Pending::default();
        let chat = SessionId::new();
        let one = pending.mark(chat, link("https://one"));
        let two = pending.mark(chat, link("https://two"));
        assert_eq!(pending.take(&chat, &two), [link("https://two")]);
        pending.forget(&chat);
        assert!(pending.take(&chat, &one).is_empty());
    }
}
