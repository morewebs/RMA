//! An App's guess at the user's next message: whether to ask for one, and what
//! becomes of it. The guess waits in the chat's empty message box. RMA never
//! sends it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use openremote_core::{EventPayload, Harness, Session, SessionId, SessionStatus};

use super::{Supervisor, SupervisorError, lock_recovering};

/// A guess longer than this is no quick next message.
const LONGEST: usize = 400;

/// The user's choice per App, kept in `prompt-suggestions.json` in the data
/// folder. The App's own settings are read for the first answer and never
/// written, so its terminal goes on as the user set it up.
pub(super) struct Suggestions {
    file: PathBuf,
    chosen: StdMutex<BTreeMap<String, bool>>,
}

impl Suggestions {
    pub(super) fn open(dir: &Path) -> Self {
        let file = dir.join("prompt-suggestions.json");
        let chosen = std::fs::read_to_string(&file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            chosen: StdMutex::new(chosen),
        }
    }

    fn is_on(&self, harness: &str) -> bool {
        let chosen = lock_recovering(&self.chosen).get(harness).copied();
        chosen
            .unwrap_or_else(|| harness != "claude" || openremote_claude::config::suggests_prompts())
    }

    /// Say on each App that has suggestions whether they are on.
    pub(super) fn mark(&self, harnesses: &mut [Harness]) {
        for harness in harnesses {
            if harness.prompt_suggestions.is_some() {
                harness.prompt_suggestions = Some(self.is_on(&harness.id));
            }
        }
    }

    fn choose(&self, harness: &str, on: bool) -> std::io::Result<()> {
        let mut chosen = lock_recovering(&self.chosen);
        let mut next = chosen.clone();
        next.insert(harness.to_string(), on);
        let raw = serde_json::to_vec_pretty(&next).expect("choices serialize");
        openremote_core::fsx::write_private(&self.file, &raw)?;
        *chosen = next;
        Ok(())
    }
}

/// The guess as one line, or nothing where it is no message to offer.
fn one_message(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty() && line.chars().count() <= LONGEST).then_some(line)
}

impl Supervisor {
    fn has_suggestions(&self, harness: &str) -> bool {
        let registry = self.registry.read().expect("registry lock");
        registry
            .harnesses()
            .iter()
            .any(|h| h.id == harness && h.prompt_suggestions.is_some())
    }

    /// Whether a chat's App is to guess. Nobody types in a worker's chat, and
    /// on a connection of the user's own each guess is a request they pay for
    /// or their server has to answer.
    pub(super) fn wants_suggestions(&self, session: &Session) -> bool {
        session.parent.is_none()
            && session.endpoint_id.is_none()
            && self.has_suggestions(&session.harness)
            && self.suggestions.is_on(&session.harness)
    }

    /// Turn an App's guesses on or off, in the chats that run now too. One
    /// that started without them has them from its App's next start.
    pub async fn set_prompt_suggestions(
        self: &Arc<Self>,
        harness: &str,
        on: bool,
    ) -> Result<(), SupervisorError> {
        if !self.has_suggestions(harness) {
            return Err(SupervisorError::Harness(
                "this App has no suggestions for the next message".into(),
            ));
        }
        self.suggestions
            .choose(harness, on)
            .map_err(|e| SupervisorError::Conflict(format!("the choice was not saved: {e}")))?;
        self.bump_workspace_rev();
        let drivers: Vec<_> = {
            let sessions = self.sessions.lock().await;
            sessions
                .iter()
                .filter(|(id, _)| self.session(id).is_ok_and(|s| s.harness == harness))
                .map(|(_, entry)| Arc::clone(&entry.driver))
                .collect()
        };
        // A driver can be busy writing, and the switch waits for none. One that
        // cannot be told goes on guessing, and `suggested` drops what it says.
        let harness = harness.to_string();
        let supervisor = Arc::clone(self);
        tokio::spawn(async move {
            for driver in drivers {
                let mut driver = driver.lock().await;
                // Read here, so the last of two quick presses is what holds.
                let on = supervisor.suggestions.is_on(&harness);
                let _ = driver.set_prompt_suggestions(on).await;
            }
        });
        Ok(())
    }

    /// Offer a guess, unless the chat has moved on or the user turned them off.
    pub(super) fn suggested(&self, id: &SessionId, text: &str) -> Result<(), SupervisorError> {
        let session = self.session(id)?;
        let Some(text) = one_message(text) else {
            return Ok(());
        };
        if session.status == SessionStatus::Idle && self.suggestions.is_on(&session.harness) {
            let turn = self.current_turn(id);
            self.emit_all(id, vec![EventPayload::PromptSuggested { turn, text }])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_kept_and_belongs_to_one_app() {
        let dir = std::env::temp_dir().join(format!("or-suggestions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let suggestions = Suggestions::open(&dir);
        suggestions.choose("claude", false).expect("saved");
        assert!(!suggestions.is_on("claude"));
        assert!(suggestions.is_on("mine"));
        assert!(!Suggestions::open(&dir).is_on("claude"), "after a restart");
        suggestions.choose("claude", true).expect("saved");
        assert!(Suggestions::open(&dir).is_on("claude"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_guess_is_one_short_line() {
        assert_eq!(
            one_message(" run the\n tests ").as_deref(),
            Some("run the tests")
        );
        assert_eq!(one_message(" \n"), None);
        assert_eq!(one_message(&"a".repeat(LONGEST + 1)), None);
    }
}
