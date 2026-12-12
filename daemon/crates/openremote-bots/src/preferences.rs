//! Per-user Bot roster preferences (`pinned`, `hidden`, `paused_for_user`,
//! and notification loudness) stored atomically outside `bot.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::BotError;
use crate::store::write_atomic;

const PREFERENCES_FILENAME: &str = "bots-preferences.json";
const PREFS_SCHEMA_VERSION: u32 = 1;

/// Notification volume for one Bot for a specific user.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyLevel {
    #[default]
    All,
    NeedsYouOnly,
    Muted,
}

/// Per-user preference overrides for one Bot.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotUserPreference {
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub paused_for_user: bool,
    #[serde(default)]
    pub notify_level: NotifyLevel,
}

/// Patch payload for updating a user's preference for one Bot.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct BotPreferencePatch {
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub paused_for_user: Option<bool>,
    #[serde(default)]
    pub notify_level: Option<NotifyLevel>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PreferencesFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    actors: BTreeMap<String, BTreeMap<String, BotUserPreference>>,
}

fn default_version() -> u32 {
    PREFS_SCHEMA_VERSION
}

impl Default for PreferencesFile {
    fn default() -> Self {
        Self {
            version: PREFS_SCHEMA_VERSION,
            actors: BTreeMap::new(),
        }
    }
}

/// Persistent file store for per-user Bot roster preferences.
#[derive(Clone, Debug)]
pub struct PreferencesStore {
    path: PathBuf,
}

impl PreferencesStore {
    /// Creates a store rooted at `<data_dir>/bots-preferences.json`.
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            path: data_dir.as_ref().join(PREFERENCES_FILENAME),
        }
    }

    fn load(&self) -> Result<PreferencesFile, BotError> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(PreferencesFile::default())
            }
            Err(err) => Err(BotError::Io(err)),
        }
    }

    fn save(&self, file: &PreferencesFile) -> Result<(), BotError> {
        let mut encoded = serde_json::to_string_pretty(file)?;
        encoded.push('\n');
        write_atomic(&self.path, encoded.as_bytes())?;
        Ok(())
    }

    /// Reads all Bot preferences for `actor_id` (default `"local"`).
    pub fn list_for_actor(
        &self,
        actor_id: &str,
    ) -> Result<BTreeMap<String, BotUserPreference>, BotError> {
        let file = self.load()?;
        Ok(file.actors.get(actor_id).cloned().unwrap_or_default())
    }

    /// Reads preferences for one `(actor_id, bot_id)`.
    pub fn get(&self, actor_id: &str, bot_id: &str) -> Result<BotUserPreference, BotError> {
        let file = self.load()?;
        Ok(file
            .actors
            .get(actor_id)
            .and_then(|m| m.get(bot_id))
            .cloned()
            .unwrap_or_default())
    }

    /// Applies `patch` to `(actor_id, bot_id)` and persists atomically.
    pub fn update(
        &self,
        actor_id: &str,
        bot_id: &str,
        patch: &BotPreferencePatch,
    ) -> Result<BotUserPreference, BotError> {
        let mut file = self.load()?;
        let entry = file
            .actors
            .entry(actor_id.to_string())
            .or_default()
            .entry(bot_id.to_string())
            .or_default();
        if let Some(pinned) = patch.pinned {
            entry.pinned = pinned;
        }
        if let Some(hidden) = patch.hidden {
            entry.hidden = hidden;
        }
        if let Some(paused) = patch.paused_for_user {
            entry.paused_for_user = paused;
        }
        if let Some(level) = patch.notify_level {
            entry.notify_level = level;
        }
        let updated = entry.clone();
        self.save(&file)?;
        Ok(updated)
    }
}
