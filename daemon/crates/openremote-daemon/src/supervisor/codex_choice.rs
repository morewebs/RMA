//! Which Codex to use where the ChatGPT desktop app has one as well: that one
//! or the CLI. RMA picks one that starts until the user says otherwise.

use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;

use openremote_core::CodexKind;
use serde::{Deserialize, Serialize};

use super::{Supervisor, SupervisorError, lock_recovering};

const FILE: &str = "codex-choice.json";

#[derive(Serialize, Deserialize)]
struct Kept {
    chosen: CodexKind,
}

/// The choice as kept in the data folder. Nothing there, or nothing that can
/// be read, is no choice.
pub(crate) fn read(dir: &Path) -> Option<CodexKind> {
    let raw = std::fs::read(dir.join(FILE)).ok()?;
    serde_json::from_slice::<Kept>(&raw)
        .ok()
        .map(|kept| kept.chosen)
}

pub(super) struct CodexChoice {
    file: PathBuf,
    chosen: StdMutex<Option<CodexKind>>,
}

impl CodexChoice {
    pub(super) fn open(dir: &Path) -> Self {
        Self {
            file: dir.join(FILE),
            chosen: StdMutex::new(read(dir)),
        }
    }

    pub(super) fn get(&self) -> Option<CodexKind> {
        *lock_recovering(&self.chosen)
    }

    fn choose(&self, kind: CodexKind) -> std::io::Result<()> {
        let mut chosen = lock_recovering(&self.chosen);
        let raw = serde_json::to_vec_pretty(&Kept { chosen: kind }).expect("a choice serializes");
        openremote_core::fsx::write_private(&self.file, &raw)?;
        *chosen = Some(kind);
        Ok(())
    }
}

impl Supervisor {
    /// Use this Codex from now on. A chat that runs goes on with the one it
    /// started with. The choice stands while its Codex cannot start, and the
    /// other one is used until it can.
    pub async fn choose_codex(&self, kind: CodexKind) -> Result<(), SupervisorError> {
        if !self.look().0.has_codex(kind) {
            return Err(SupervisorError::Harness(
                match kind {
                    CodexKind::DesktopApp => "The ChatGPT app’s Codex isn’t on this computer.",
                    CodexKind::Cli => "The Codex CLI isn’t on this computer.",
                }
                .into(),
            ));
        }
        self.codex_choice
            .choose(kind)
            .map_err(|e| SupervisorError::Conflict(format!("the choice was not saved: {e}")))?;
        self.change_codex().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_kept_and_a_broken_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let choice = CodexChoice::open(dir.path());
        assert_eq!(choice.get(), None);
        for kind in [CodexKind::Cli, CodexKind::DesktopApp] {
            choice.choose(kind).unwrap();
            assert_eq!(choice.get(), Some(kind));
            assert_eq!(CodexChoice::open(dir.path()).get(), Some(kind));
        }
        for broken in ["", "{", r#"{"chosen":"another"}"#] {
            std::fs::write(dir.path().join(FILE), broken).unwrap();
            assert_eq!(read(dir.path()), None);
        }
    }
}
