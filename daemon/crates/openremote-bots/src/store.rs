//! File-first bot store rooted at `<data_dir>/bots/<bot-id>/`.
//!
//! Layout per bot:
//! - `bot.json` - identity, App binding, permission and memory mode, schedules
//! - `SOUL.md` - plain Markdown persona, duties, and escalation rules
//! - `MEMORY.md` - plain Markdown durable memory
//! - `MEMORY.history/<timestamp>-<seq>.md` - pre-write snapshots for 1-click Undo
//! - `connectors.json` - typed connector configs (keychain references only)
//! - `acl.json` - per-connector allowlists and event filters
//! - `workspace/` - default working directory isolated from user repositories
//! - `memory-upkeep.json` - the `MEMORY.md` version the last Memory Upkeep left behind
//! - `automations.json` - optional bot automations (created when populated)

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::Utc;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::acl::BotAcl;
use crate::hash::sha256_hex;
use crate::memory_file::{
    MemoryPage, UpkeepRefusal, memory_fingerprint, memory_page, parse_upkeep_reply,
};
use crate::model::{
    BotAutomationSpec, BotConfig, BotError, BotGroup, ConnectorsConfig, MemoryMode, MemorySnapshot,
    normalize_handle, now_ms, validate_bot_id,
};
use crate::templates::find_template;

const BOT_JSON: &str = "bot.json";
const SOUL_MD: &str = "SOUL.md";
const MEMORY_MD: &str = "MEMORY.md";
const MEMORY_HISTORY_DIR: &str = "MEMORY.history";
const CONNECTORS_JSON: &str = "connectors.json";
const ACL_JSON: &str = "acl.json";
const AUTOMATIONS_JSON: &str = "automations.json";
const GROUPS_JSON: &str = "groups.json";
const WORKSPACE_DIR: &str = "workspace";
const UPKEEP_JSON: &str = "memory-upkeep.json";
const WEBHOOKS_DIR: &str = "webhooks";
/// Saved webhook bodies kept per bot. Older ones are removed.
const MAX_SAVED_WEBHOOKS: usize = 50;

/// Held across every read-change-write of a `MEMORY.md`, so a fact added while
/// the file is being replaced is not lost.
static MEMORY_WRITE: Mutex<()> = Mutex::new(());

fn lock_memory() -> MutexGuard<'static, ()> {
    MEMORY_WRITE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct UpkeepState {
    /// Fingerprint of `MEMORY.md` as the last upkeep left it.
    #[serde(default)]
    memory_sha256: String,
    /// Fingerprint of the file that upkeep was made from. After an Undo it is
    /// back, and tidying it again would only override the owner.
    #[serde(default)]
    read_sha256: String,
}

/// A fact added to `MEMORY.md`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemoryAppend {
    pub snapshot: MemorySnapshot,
    /// The file it was added to.
    pub before: String,
    /// The file with it.
    pub after: String,
}

/// What came of a Memory Upkeep reply that was accepted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpkeepOutcome {
    /// Saved. The snapshot holds the file as it was, for Undo.
    Saved(MemorySnapshot),
    /// The reply left the file as it is.
    Unchanged,
}

/// Why a Memory Upkeep reply was not saved.
#[derive(Debug, Error)]
pub enum UpkeepError {
    #[error(transparent)]
    Refused(#[from] UpkeepRefusal),
    #[error("the App keeps this bot's memory itself")]
    NativeMemory,
    #[error(transparent)]
    Bot(#[from] BotError),
}

/// Full in-memory snapshot of one bot directory.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BotRecord {
    pub config: BotConfig,
    pub soul_md: String,
    pub memory_md: String,
    pub connectors: ConnectorsConfig,
    pub acl: BotAcl,
    pub root_dir: PathBuf,
    pub workspace_dir: PathBuf,
}

/// Result returned by [`BotStore::undo_memory`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UndoMemoryResult {
    pub restored_snapshot: MemorySnapshot,
    pub restored_content: String,
    pub previous_content: String,
}

/// Persistent file-first store managing bot folders under `<data_dir>/bots/`.
#[derive(Clone, Debug)]
pub struct BotStore {
    bots_dir: PathBuf,
}

impl BotStore {
    /// Creates a store rooted at `<data_dir>/bots`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            bots_dir: data_dir.into().join("bots"),
        }
    }

    /// Creates a store directly rooted at an explicit `bots` directory.
    pub fn from_bots_dir(bots_dir: impl Into<PathBuf>) -> Self {
        Self {
            bots_dir: bots_dir.into(),
        }
    }

    /// Returns the `<data_dir>/bots` directory path.
    pub fn bots_root(&self) -> &Path {
        &self.bots_dir
    }

    /// Returns the validated directory path for `bot_id`.
    pub fn bot_dir(&self, bot_id: &str) -> Result<PathBuf, BotError> {
        validate_bot_id(bot_id)?;
        let candidate = self.bots_dir.join(bot_id);
        if !candidate.starts_with(&self.bots_dir) {
            return Err(BotError::InvalidBotId(bot_id.to_string()));
        }
        Ok(candidate)
    }

    /// Returns the validated `workspace/` directory path for `bot_id`.
    pub fn workspace_dir(&self, bot_id: &str) -> Result<PathBuf, BotError> {
        Ok(self.bot_dir(bot_id)?.join(WORKSPACE_DIR))
    }

    /// Creates a new bot directory with all required files and `workspace/`.
    pub fn create_bot(
        &self,
        config: &BotConfig,
        soul_md: &str,
        initial_memory_md: &str,
    ) -> Result<BotRecord, BotError> {
        config.validate()?;
        let root_dir = self.bot_dir(&config.id)?;
        if root_dir.exists() {
            return Err(BotError::AlreadyExists(config.id.clone()));
        }

        let workspace_dir = root_dir.join(WORKSPACE_DIR);
        let history_dir = root_dir.join(MEMORY_HISTORY_DIR);
        create_private_dir(&self.bots_dir)?;
        create_private_dir(&root_dir)?;
        create_private_dir(&workspace_dir)?;
        create_private_dir(&history_dir)?;

        let connectors = ConnectorsConfig::default();
        let acl = match &config.owner_name {
            Some(owner) => BotAcl::for_owner(owner),
            None => BotAcl::default(),
        };

        write_json_atomic(&root_dir.join(BOT_JSON), config)?;
        write_atomic(&root_dir.join(SOUL_MD), soul_md.as_bytes())?;
        write_atomic(&root_dir.join(MEMORY_MD), initial_memory_md.as_bytes())?;
        write_json_atomic(&root_dir.join(CONNECTORS_JSON), &connectors)?;
        write_json_atomic(&root_dir.join(ACL_JSON), &acl)?;

        Ok(BotRecord {
            config: config.clone(),
            soul_md: soul_md.to_string(),
            memory_md: initial_memory_md.to_string(),
            connectors,
            acl,
            root_dir,
            workspace_dir,
        })
    }

    /// Creates a new bot directly from one of the curated starter templates.
    pub fn create_from_template(
        &self,
        template_id: &str,
        bot_id: &str,
        harness_id: &str,
        owner_name: Option<String>,
    ) -> Result<BotRecord, BotError> {
        let template = find_template(template_id)
            .ok_or_else(|| BotError::NotFound(format!("template '{template_id}'")))?;
        let config = template.to_bot_config(bot_id, harness_id, owner_name)?;
        self.create_bot(&config, template.soul_md, template.initial_memory_md)
    }

    /// Loads `bot.json` for `bot_id`.
    pub fn get_bot(&self, bot_id: &str) -> Result<BotConfig, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        read_json(&dir.join(BOT_JSON))
    }

    /// Loads the complete bot directory into a [`BotRecord`].
    pub fn load_bot(&self, bot_id: &str) -> Result<BotRecord, BotError> {
        let root_dir = self.existing_bot_dir(bot_id)?;
        let config: BotConfig = read_json(&root_dir.join(BOT_JSON))?;
        let soul_md = read_text_or_empty(&root_dir.join(SOUL_MD))?;
        let memory_md = read_text_or_empty(&root_dir.join(MEMORY_MD))?;
        let connectors = self.read_connectors(bot_id)?;
        let acl = self.read_acl(bot_id)?;
        let workspace_dir = root_dir.join(WORKSPACE_DIR);
        Ok(BotRecord {
            config,
            soul_md,
            memory_md,
            connectors,
            acl,
            root_dir,
            workspace_dir,
        })
    }

    /// Lists all active (non-soft-deleted) bots sorted by `id`.
    pub fn list_bots(&self) -> Result<Vec<BotConfig>, BotError> {
        Ok(self
            .list_bots_including_deleted()?
            .into_iter()
            .filter(|b| !b.is_deleted())
            .collect())
    }

    /// Lists all valid bots sorted by `id`, including soft-deleted tombstones.
    pub fn list_bots_including_deleted(&self) -> Result<Vec<BotConfig>, BotError> {
        if !self.bots_dir.exists() {
            return Ok(Vec::new());
        }
        let mut bots: Vec<BotConfig> = Vec::new();
        for entry in fs::read_dir(&self.bots_dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if validate_bot_id(&name).is_err() {
                continue;
            }
            let manifest = entry.path().join(BOT_JSON);
            if manifest.is_file() {
                bots.push(read_json(&manifest)?);
            }
        }
        bots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(bots)
    }

    /// Updates `bot.json` atomically for an existing bot.
    pub fn save_bot(&self, config: &BotConfig) -> Result<(), BotError> {
        config.validate()?;
        let dir = self.existing_bot_dir(&config.id)?;
        write_json_atomic(&dir.join(BOT_JSON), config)
    }

    /// Soft-deletes a bot by recording `deleted_at`, disabling and pausing it,
    /// while retaining its directory as a tombstone for existing chats.
    pub fn soft_delete_bot(&self, bot_id: &str) -> Result<BotConfig, BotError> {
        let mut cfg = self.get_bot(bot_id)?;
        cfg.deleted_at = Some(now_ms());
        cfg.enabled = false;
        cfg.paused = true;
        self.save_bot(&cfg)?;
        Ok(cfg)
    }

    /// Permanently deletes a bot directory and all of its files.
    pub fn delete_bot(&self, bot_id: &str) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// Duplicates a bot's config, `SOUL.md`, delegation list, skills, and paused
    /// automations into a new bot slug with a fresh empty `MEMORY.md`.
    pub fn duplicate_bot(
        &self,
        source_id: &str,
        new_id: &str,
        new_name: Option<&str>,
        new_handle: Option<&str>,
    ) -> Result<BotRecord, BotError> {
        validate_bot_id(new_id)?;
        let src = self.load_bot(source_id)?;
        let mut cfg = src.config.clone();
        cfg.id = new_id.to_string();
        cfg.name = new_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} (Copy)", src.config.name));
        cfg.handle = match new_handle {
            Some(h) if !h.trim().is_empty() => normalize_handle(h)?,
            _ => normalize_handle(new_id)?,
        };
        cfg.created_at = now_ms();
        cfg.deleted_at = None;
        cfg.enabled = true;
        cfg.paused = false;

        let record = self.create_bot(&cfg, &src.soul_md, "")?;
        let mut automations = self.read_automations(source_id)?;
        for item in &mut automations {
            item.paused = true;
        }
        if !automations.is_empty() {
            self.write_automations(new_id, &automations)?;
        }
        Ok(record)
    }

    /// Snapshots `MEMORY.md` to `MEMORY.history/` and clears it ("reset what
    /// this Bot knows about me").
    pub fn reset_bot_memory(&self, bot_id: &str) -> Result<MemorySnapshot, BotError> {
        self.write_memory(bot_id, "")
    }

    /// Lists persisted Bot Groups from `<bots_dir>/groups.json`.
    pub fn list_groups(&self) -> Result<Vec<BotGroup>, BotError> {
        let path = self.bots_dir.join(GROUPS_JSON);
        if !path.exists() {
            return Ok(Vec::new());
        }
        read_json(&path)
    }

    /// Inserts or replaces a persisted Bot Group in `<bots_dir>/groups.json`.
    pub fn save_group(&self, mut group: BotGroup) -> Result<BotGroup, BotError> {
        validate_bot_id(&group.id)?;
        if group.created_at <= 0 {
            group.created_at = now_ms();
        }
        let mut groups = self.list_groups()?;
        if let Some(slot) = groups.iter_mut().find(|g| g.id == group.id) {
            *slot = group.clone();
        } else {
            groups.push(group.clone());
        }
        create_private_dir(&self.bots_dir)?;
        write_json_atomic(&self.bots_dir.join(GROUPS_JSON), &groups)?;
        Ok(group)
    }

    /// Deletes a persisted Bot Group by id, returning `true` if removed.
    pub fn delete_group(&self, group_id: &str) -> Result<bool, BotError> {
        let mut groups = self.list_groups()?;
        let before = groups.len();
        groups.retain(|g| g.id != group_id);
        let removed = groups.len() != before;
        if removed {
            create_private_dir(&self.bots_dir)?;
            write_json_atomic(&self.bots_dir.join(GROUPS_JSON), &groups)?;
        }
        Ok(removed)
    }

    /// Reads `SOUL.md` for `bot_id`.
    pub fn read_soul(&self, bot_id: &str) -> Result<String, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        read_text_or_empty(&dir.join(SOUL_MD))
    }

    /// Writes `SOUL.md` atomically for `bot_id`.
    pub fn write_soul(&self, bot_id: &str, content: &str) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        write_atomic(&dir.join(SOUL_MD), content.as_bytes())?;
        Ok(())
    }

    /// Reads `MEMORY.md` for `bot_id`.
    pub fn read_memory(&self, bot_id: &str) -> Result<String, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        read_text_or_empty(&dir.join(MEMORY_MD))
    }

    /// Snapshots the existing `MEMORY.md` into `MEMORY.history/<timestamp>-<seq>.md`
    /// and then replaces `MEMORY.md` atomically with `content`.
    pub fn write_memory(&self, bot_id: &str, content: &str) -> Result<MemorySnapshot, BotError> {
        let _guard = lock_memory();
        self.write_memory_locked(bot_id, content)
    }

    /// [`Self::write_memory`], but only if the file is still the version with
    /// this [`memory_fingerprint`]. `None` means it has changed and nothing was
    /// written.
    pub fn replace_memory_if_unchanged(
        &self,
        bot_id: &str,
        content: &str,
        fingerprint: &str,
    ) -> Result<Option<MemorySnapshot>, BotError> {
        let _guard = lock_memory();
        if memory_fingerprint(&self.read_memory(bot_id)?) != fingerprint {
            return Ok(None);
        }
        self.write_memory_locked(bot_id, content).map(Some)
    }

    /// Reads one page of `MEMORY.md` from byte `offset`.
    pub fn read_memory_page(
        &self,
        bot_id: &str,
        offset: usize,
        max_bytes: usize,
    ) -> Result<MemoryPage, BotError> {
        Ok(memory_page(&self.read_memory(bot_id)?, offset, max_bytes))
    }

    /// Whether a Memory Upkeep turn has anything to do: RMA keeps the memory,
    /// there is some, and the last upkeep neither read nor wrote this version.
    pub fn memory_upkeep_due(&self, bot_id: &str) -> Result<bool, BotError> {
        if self.get_bot(bot_id)?.memory_mode != MemoryMode::Openremote {
            return Ok(false);
        }
        let memory = self.read_memory(bot_id)?;
        if memory.trim().is_empty() {
            return Ok(false);
        }
        // A missing or damaged record only costs one more upkeep.
        let last: UpkeepState =
            read_json(&self.bot_dir(bot_id)?.join(UPKEEP_JSON)).unwrap_or_default();
        let now = memory_fingerprint(&memory);
        Ok(last.memory_sha256 != now && last.read_sha256 != now)
    }

    /// Saves the new `MEMORY.md` from a Memory Upkeep reply, if the reply is
    /// sound and was made from the file as it is now.
    pub fn apply_memory_upkeep(
        &self,
        bot_id: &str,
        reply: &str,
    ) -> Result<UpkeepOutcome, UpkeepError> {
        if self.get_bot(bot_id)?.memory_mode != MemoryMode::Openremote {
            return Err(UpkeepError::NativeMemory);
        }
        let _guard = lock_memory();
        let current = self.read_memory(bot_id)?;
        let next = parse_upkeep_reply(reply, &current)?;
        let read_sha256 = memory_fingerprint(&current);
        let (outcome, kept) = if next.trim() == current.trim() {
            (UpkeepOutcome::Unchanged, current)
        } else {
            let snapshot = self.write_memory_locked(bot_id, &next)?;
            (UpkeepOutcome::Saved(snapshot), next)
        };
        // The memory is saved by now. Without this record the next upkeep runs
        // once more, which is no reason to report a failure.
        let _ = write_json_atomic(
            &self.bot_dir(bot_id)?.join(UPKEEP_JSON),
            &UpkeepState {
                memory_sha256: memory_fingerprint(&kept),
                read_sha256,
            },
        );
        Ok(outcome)
    }

    /// Saves a webhook body in the bot's workspace, where its App can read it,
    /// and returns the file. Only the newest [`MAX_SAVED_WEBHOOKS`] are kept.
    pub fn save_webhook_body(
        &self,
        bot_id: &str,
        delivery_id: &str,
        body: &str,
    ) -> Result<PathBuf, BotError> {
        let dir = self
            .existing_bot_dir(bot_id)?
            .join(WORKSPACE_DIR)
            .join(WEBHOOKS_DIR);
        // The bot's App can write here, and must not be able to point the
        // daemon's own writes and clean-up somewhere else.
        if fs::symlink_metadata(&dir).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the bot's webhooks folder is a link",
            )
            .into());
        }
        // The sender picks the delivery id, so only its hash goes in the name.
        let path = dir.join(format!(
            "webhook-{:013}-{}.json",
            now_ms(),
            &sha256_hex(delivery_id.as_bytes())[..12]
        ));
        write_atomic(&path, body.as_bytes())?;

        let mut saved: Vec<String> = fs::read_dir(&dir)?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.starts_with("webhook-") && name.ends_with(".json"))
            .collect();
        saved.sort_unstable();
        for old in saved.iter().rev().skip(MAX_SAVED_WEBHOOKS) {
            // A leftover is tidied by a later delivery. This one is saved.
            let _ = fs::remove_file(dir.join(old));
        }
        Ok(path)
    }

    fn write_memory_locked(&self, bot_id: &str, content: &str) -> Result<MemorySnapshot, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let history_dir = dir.join(MEMORY_HISTORY_DIR);
        create_private_dir(&history_dir)?;

        let memory_path = dir.join(MEMORY_MD);
        let previous = read_text_or_empty(&memory_path)?;
        let existing = list_snapshots_in(&history_dir)?;
        let next_seq = existing
            .iter()
            .map(|snap| snap.seq)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let timestamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let id = format!("{timestamp}-{next_seq:04}.md");
        let snapshot_path = history_dir.join(&id);
        let prev_bytes = previous.as_bytes();

        write_atomic(&snapshot_path, prev_bytes)?;
        write_atomic(&memory_path, content.as_bytes())?;

        Ok(MemorySnapshot {
            id,
            timestamp,
            seq: next_seq,
            size_bytes: prev_bytes.len() as u64,
        })
    }

    /// Appends `entry` to `MEMORY.md`, taking a snapshot before writing.
    pub fn append_memory(&self, bot_id: &str, entry: &str) -> Result<MemorySnapshot, BotError> {
        Ok(self.append_to_memory(bot_id, entry)?.snapshot)
    }

    /// [`Self::append_memory`], with the file as it was and as it is.
    pub fn append_to_memory(&self, bot_id: &str, entry: &str) -> Result<MemoryAppend, BotError> {
        let _guard = lock_memory();
        let current = self.read_memory(bot_id)?;
        let addition = entry.trim_matches('\n');
        let next = if current.trim().is_empty() {
            format!("{addition}\n")
        } else if current.ends_with('\n') {
            format!("{current}{addition}\n")
        } else {
            format!("{current}\n{addition}\n")
        };
        Ok(MemoryAppend {
            snapshot: self.write_memory_locked(bot_id, &next)?,
            before: current,
            after: next,
        })
    }

    /// Lists all `MEMORY.history/` snapshots newest-first.
    pub fn list_memory_history(&self, bot_id: &str) -> Result<Vec<MemorySnapshot>, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let history_dir = dir.join(MEMORY_HISTORY_DIR);
        if !history_dir.exists() {
            return Ok(Vec::new());
        }
        list_snapshots_in(&history_dir)
    }

    /// Reads the raw Markdown stored in a specific snapshot inside `MEMORY.history/`.
    pub fn read_memory_snapshot(
        &self,
        bot_id: &str,
        snapshot_id: &str,
    ) -> Result<String, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = snapshot_path_checked(&dir.join(MEMORY_HISTORY_DIR), snapshot_id)?;
        if !path.is_file() {
            return Err(BotError::NotFound(format!("snapshot '{snapshot_id}'")));
        }
        Ok(fs::read_to_string(path)?)
    }

    /// Performs a 1-click Undo on `MEMORY.md`, restoring the most recent
    /// snapshot in `MEMORY.history/` atomically before removing that snapshot so
    /// repeated undo calls step cleanly backwards through history.
    pub fn undo_memory(&self, bot_id: &str) -> Result<UndoMemoryResult, BotError> {
        let _guard = lock_memory();
        let dir = self.existing_bot_dir(bot_id)?;
        let history_dir = dir.join(MEMORY_HISTORY_DIR);
        let history = if history_dir.exists() {
            list_snapshots_in(&history_dir)?
        } else {
            Vec::new()
        };
        let Some(latest) = history.into_iter().next() else {
            return Err(BotError::NoMemoryHistory(bot_id.to_string()));
        };

        let snapshot_path = snapshot_path_checked(&history_dir, &latest.id)?;
        let restored_content = fs::read_to_string(&snapshot_path)?;
        let memory_path = dir.join(MEMORY_MD);
        let previous_content = read_text_or_empty(&memory_path)?;

        // Write MEMORY.md atomically before deleting the snapshot so a crash
        // mid-operation cannot drop the restored version.
        write_atomic(&memory_path, restored_content.as_bytes())?;
        fs::remove_file(&snapshot_path)?;

        Ok(UndoMemoryResult {
            restored_snapshot: latest,
            restored_content,
            previous_content,
        })
    }

    /// Restores an arbitrary historical snapshot while preserving the current
    /// `MEMORY.md` as a fresh snapshot first.
    pub fn restore_memory_snapshot(
        &self,
        bot_id: &str,
        snapshot_id: &str,
    ) -> Result<MemorySnapshot, BotError> {
        let target_content = self.read_memory_snapshot(bot_id, snapshot_id)?;
        self.write_memory(bot_id, &target_content)
    }

    /// Reads and validates `connectors.json` (rejects raw secrets and unknown fields).
    pub fn read_connectors(&self, bot_id: &str) -> Result<ConnectorsConfig, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = dir.join(CONNECTORS_JSON);
        if !path.exists() {
            return Ok(ConnectorsConfig::default());
        }
        let cfg: ConnectorsConfig = read_json(&path)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates and writes `connectors.json` atomically.
    pub fn write_connectors(
        &self,
        bot_id: &str,
        connectors: &ConnectorsConfig,
    ) -> Result<(), BotError> {
        connectors.validate()?;
        let dir = self.existing_bot_dir(bot_id)?;
        write_json_atomic(&dir.join(CONNECTORS_JSON), connectors)
    }

    /// Reads `acl.json` for `bot_id`.
    pub fn read_acl(&self, bot_id: &str) -> Result<BotAcl, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = dir.join(ACL_JSON);
        if !path.exists() {
            return Ok(BotAcl::default());
        }
        read_json(&path)
    }

    /// Writes `acl.json` atomically for `bot_id`.
    pub fn write_acl(&self, bot_id: &str, acl: &BotAcl) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        write_json_atomic(&dir.join(ACL_JSON), acl)
    }

    /// Reads `automations.json` for `bot_id`, returning an empty list if absent.
    pub fn read_automations(&self, bot_id: &str) -> Result<Vec<BotAutomationSpec>, BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        let path = dir.join(AUTOMATIONS_JSON);
        if !path.exists() {
            return Ok(Vec::new());
        }
        read_json(&path)
    }

    /// Writes `automations.json` atomically for `bot_id`.
    pub fn write_automations(
        &self,
        bot_id: &str,
        automations: &[BotAutomationSpec],
    ) -> Result<(), BotError> {
        let dir = self.existing_bot_dir(bot_id)?;
        write_json_atomic(&dir.join(AUTOMATIONS_JSON), &automations)
    }

    fn existing_bot_dir(&self, bot_id: &str) -> Result<PathBuf, BotError> {
        let dir = self.bot_dir(bot_id)?;
        let meta = match fs::symlink_metadata(&dir) {
            Ok(m) => m,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(BotError::NotFound(bot_id.to_string()));
            }
            Err(err) => return Err(BotError::Io(err)),
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(BotError::NotFound(bot_id.to_string()));
        }
        if !dir.join(BOT_JSON).is_file() {
            return Err(BotError::NotFound(bot_id.to_string()));
        }
        Ok(dir)
    }
}

/// Parses `<timestamp>-<seq>.md` snapshot filenames while rejecting path
/// traversal or unexpected characters.
pub(crate) fn parse_snapshot_filename(name: &str) -> Option<(String, u32)> {
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return None;
    }
    let stem = name.strip_suffix(".md")?;
    let (ts, seq_str) = stem.rsplit_once('-')?;
    if ts.is_empty() || ts.len() > 32 || seq_str.is_empty() || seq_str.len() > 10 {
        return None;
    }
    if !ts
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    if !seq_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seq: u32 = seq_str.parse().ok()?;
    Some((ts.to_string(), seq))
}

fn snapshot_path_checked(history_dir: &Path, snapshot_id: &str) -> Result<PathBuf, BotError> {
    if parse_snapshot_filename(snapshot_id).is_none() {
        return Err(BotError::InvalidSnapshotId(snapshot_id.to_string()));
    }
    let candidate = history_dir.join(snapshot_id);
    if !candidate.starts_with(history_dir) {
        return Err(BotError::InvalidSnapshotId(snapshot_id.to_string()));
    }
    Ok(candidate)
}

fn list_snapshots_in(history_dir: &Path) -> Result<Vec<MemorySnapshot>, BotError> {
    let mut snapshots = Vec::new();
    for entry in fs::read_dir(history_dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_file() || file_type.is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Some((timestamp, seq)) = parse_snapshot_filename(&name) else {
            continue;
        };
        let size_bytes = entry.metadata()?.len();
        snapshots.push(MemorySnapshot {
            id: name,
            timestamp,
            seq,
            size_bytes,
        });
    }
    snapshots.sort_by(|a, b| {
        b.seq
            .cmp(&a.seq)
            .then_with(|| b.timestamp.cmp(&a.timestamp))
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(snapshots)
}

fn read_text_or_empty(path: &Path) -> Result<String, BotError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(BotError::Io(err)),
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, BotError> {
    let raw = fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), BotError> {
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    write_atomic(path, json.as_bytes())?;
    Ok(())
}

/// Writes `bytes` to `path` via a unique sibling temp file, fsync, owner-only
/// Unix mode (`0o600`), and atomic rename.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }
    let mut tmp: OsString = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        Uuid::new_v4().simple()
    ));
    let tmp = PathBuf::from(tmp);

    let write_res = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = restrict_file(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn restrict_file(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
