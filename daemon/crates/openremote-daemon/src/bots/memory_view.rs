//! How much of its bot's `MEMORY.md` each chat has seen, so that none
//! replaces the file from a partial view of it.
//!
//! The record is `memory-view.json` in the chat's own folder: it outlives a
//! restart, as the brief the chat was told does, and goes with the chat. It
//! holds places in the file, never its text. A record that is missing, or
//! from a conversation the App has shortened or left since, means nothing was
//! seen, which costs one more read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openremote_bots::MemoryView;
use openremote_core::store::session_dir;
use openremote_core::{SessionId, fsx};
use serde::{Deserialize, Serialize};

use crate::ledger::Stretch;
use crate::supervisor::lock_recovering;

const VIEW_JSON: &str = "memory-view.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Seen {
    stretch: Stretch,
    view: MemoryView,
}

#[derive(Clone, Debug)]
pub(crate) struct MemoryViews {
    dir: PathBuf,
    /// What briefs on their way to their Apps show. Also the lock on the files.
    sent: Arc<Mutex<HashMap<SessionId, Seen>>>,
}

impl MemoryViews {
    pub fn in_data_dir(dir: impl AsRef<Path>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
            sent: Arc::default(),
        }
    }

    /// A brief was written for the chat, with this memory in it.
    pub fn brief_written(&self, chat: &SessionId, stretch: Stretch, memory: Option<&str>) {
        let mut sent = lock_recovering(&self.sent);
        match memory {
            Some(memory) => {
                let view = MemoryView::of_brief(memory);
                sent.insert(*chat, Seen { stretch, view });
            }
            None => {
                sent.remove(chat);
            }
        }
    }

    /// The last brief written for the chat reached its agent.
    pub fn brief_arrived(&self, chat: &SessionId) {
        let mut sent = lock_recovering(&self.sent);
        if let Some(Seen { stretch, view }) = sent.remove(chat) {
            // Pages it has read of the same file still count.
            let mut seen = self.load(chat, &stretch);
            seen.join(&view);
            self.save(chat, stretch, seen);
        }
    }

    /// What the chat's agent has seen, in the conversation it is in `now`.
    pub fn of(&self, chat: &SessionId, now: &Stretch) -> MemoryView {
        let _files = lock_recovering(&self.sent);
        self.load(chat, now)
    }

    /// The chat's agent read or wrote some of the file.
    pub fn change(&self, chat: &SessionId, now: Stretch, f: impl FnOnce(&mut MemoryView)) {
        let _files = lock_recovering(&self.sent);
        let mut view = self.load(chat, &now);
        f(&mut view);
        self.save(chat, now, view);
    }

    fn file(&self, chat: &SessionId) -> PathBuf {
        session_dir(&self.dir, chat).join(VIEW_JSON)
    }

    fn load(&self, chat: &SessionId, now: &Stretch) -> MemoryView {
        std::fs::read(self.file(chat))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Seen>(&bytes).ok())
            .filter(|seen| seen.stretch.goes_on_in(now))
            .map(|seen| seen.view)
            .unwrap_or_default()
    }

    fn save(&self, chat: &SessionId, stretch: Stretch, view: MemoryView) {
        let file = self.file(chat);
        // A chat without a folder was deleted.
        if !file.parent().is_some_and(Path::is_dir) {
            return;
        }
        let written = serde_json::to_vec(&Seen { stretch, view })
            .map_err(std::io::Error::other)
            .and_then(|bytes| fsx::write_private(&file, &bytes));
        if let Err(e) = written {
            eprintln!("warning: {} can't be written: {e}", file.display());
            // The old one could say the agent saw what it has not.
            let _ = std::fs::remove_file(&file);
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_bots::memory_page;

    use super::*;

    #[test]
    fn a_view_lasts_as_long_as_the_agent_remembers() {
        let tmp = tempfile::tempdir().unwrap();
        let views = MemoryViews::in_data_dir(tmp.path());
        let chat = SessionId::new();
        let folder = session_dir(tmp.path(), &chat);
        std::fs::create_dir_all(&folder).unwrap();
        let memory = format!("# Memory\n{}", "- fact\n".repeat(3_000));
        let start = Stretch::default();
        let named = Stretch {
            conversation: Some("a".into()),
            ..start.clone()
        };

        // A brief that never arrived showed nothing.
        views.brief_written(&chat, start.clone(), Some(&memory));
        assert_eq!(views.of(&chat, &start).first_unseen(&memory), Some(0));
        views.brief_arrived(&chat);
        // The App named the conversation meanwhile: it is still the same one.
        let from = views.of(&chat, &named).first_unseen(&memory).unwrap();
        assert!(from > 0);
        let rest = memory_page(&memory, from, memory.len());
        views.change(&chat, named.clone(), |view| view.note_page(&rest));
        // It outlives a restart, and the same brief again takes nothing away.
        let views = MemoryViews::in_data_dir(tmp.path());
        views.brief_written(&chat, named.clone(), Some(&memory));
        views.brief_arrived(&chat);
        assert!(views.of(&chat, &named).is_whole(&memory));

        let kept = std::fs::read_to_string(folder.join(VIEW_JSON)).unwrap();
        assert!(!kept.contains("fact"), "{kept}");

        let shortened = Stretch {
            compactions: 1,
            ..named.clone()
        };
        let over = Stretch {
            starts: 1,
            ..start.clone()
        };
        let other = Stretch {
            conversation: Some("b".into()),
            ..start
        };
        for lost in [shortened, over, other] {
            assert_eq!(views.of(&chat, &lost).first_unseen(&memory), Some(0));
        }

        // Nothing is written for a chat that was deleted.
        std::fs::remove_dir_all(&folder).unwrap();
        views.change(&chat, named, |view| view.note_page(&rest));
        assert!(!folder.exists());
    }
}
