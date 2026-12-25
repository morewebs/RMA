//! A moved chat's conversation: it follows the chat to its new folder where
//! the harness can find it there (claude's file copied beside the new
//! folder, codex's thread resumed with the new cwd). Where it can't, the
//! chat starts a fresh conversation in the new folder and its first plain
//! message after the move carries the chat so far, condensed and marked as
//! context (`ledger/history.rs`). The transcript keeps the message as the user
//! wrote it.

use std::path::{Path, PathBuf};

use openremote_core::{EventPayload, Session, SessionId};

use super::Supervisor;

impl Supervisor {
    /// Whether the harness's own conversation follows the chat to
    /// `target` - made resumable there when it does.
    pub(super) async fn follows(&self, session: &Session, target: Option<&Path>) -> bool {
        // An earlier move already left the conversation behind, or the
        // harness never named one: the next start is fresh either way.
        if session.carry_transcript.is_some() {
            return false;
        }
        let Some(conversation) = session.harness_session_ref.clone() else {
            return false;
        };
        // A test's stand-in for a harness keeps no conversations, and the
        // machine's real ones are never touched on its behalf.
        if self.is_fixture(&session.harness) {
            return false;
        }
        let Some(backend) = self.backend(&session.harness) else {
            return false;
        };
        let Ok(account) = self.chat_home(session) else {
            return false;
        };
        let folder: PathBuf = target.map(Path::to_path_buf).unwrap_or_else(Self::home_dir);
        tokio::task::spawn_blocking(move || {
            backend.follow_conversation(&conversation, &folder, account.as_deref())
        })
        .await
        .unwrap_or(false)
    }

    /// The sentence a move note adds when the conversation stays behind -
    /// said only when there was a conversation to leave.
    pub(super) fn left_behind_note(&self, before: &Session) -> Option<String> {
        if before.next_turn == 0 {
            return None;
        }
        let harness = self
            .harnesses()
            .into_iter()
            .find(|h| h.id == before.harness)
            .map(|h| h.name)
            .unwrap_or_else(|| before.harness.clone());
        Some(format!(
            " {harness} can't take its conversation along, so it starts a fresh one there with this chat so far as context."
        ))
    }

    /// A turn ended badly. Where its App never named a conversation, such as
    /// Grok stopped as it started, the next message begins one: it is told
    /// everything, and what that turn carried waits for it again.
    pub(super) fn conversation_never_began(&self, id: &SessionId) -> Option<EventPayload> {
        if self.session(id).ok()?.harness_session_ref.is_some() {
            return None;
        }
        let from = self.ledger.never_began(id)?;
        let session = self
            .with_store(|s| s.set_carry_transcript(id, Some(from), false))
            .ok()?;
        Some(EventPayload::SessionUpdated { session })
    }

    /// The carry is spent: the message that took it reached the harness.
    pub(super) fn settle_carry(&self, id: &SessionId) {
        let Ok(session) = self.with_store(|s| s.set_carry_transcript(id, None, false)) else {
            return;
        };
        let _ = self.emit_all(id, vec![EventPayload::SessionUpdated { session }]);
    }
}
