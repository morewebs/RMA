//! Isolated secret storage keyed strictly by keychain reference id.
//!
//! Raw connector tokens never live inside `<data_dir>/bots/<bot-id>/connectors.json`
//! and are never exported into spawned App environments. On headless hosts or
//! when no platform keychain backend is plugged in, [`FileSecretStore`] stores
//! entries in a separate owner-only (`0600` on Unix) file at
//! `<data_dir>/bots-secrets.json`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use openremote_bots::{BotError, validate_keychain_ref};
use openremote_core::fsx;
use serde::{Deserialize, Serialize};
use thiserror::Error;

const SECRETS_SCHEMA_VERSION: u32 = 1;
const SECRETS_FILENAME: &str = "bots-secrets.json";

/// Errors produced by a [`SecretStore`] backend.
#[derive(Debug, Error)]
pub enum SecretError {
    #[error("invalid secret reference id: {0}")]
    InvalidRef(String),
    #[error("secret value cannot be empty")]
    EmptySecret,
    #[error("secret store lock poisoned")]
    LockPoisoned,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<BotError> for SecretError {
    fn from(err: BotError) -> Self {
        Self::InvalidRef(err.to_string())
    }
}

/// Backend contract for resolving and storing bot connector secrets by
/// keychain reference id.
pub trait SecretStore: Send + Sync {
    /// Looks up the raw secret bound to `key_ref`, returning `None` if absent.
    fn get_secret(&self, key_ref: &str) -> Result<Option<String>, SecretError>;

    /// Stores or replaces `secret` under `key_ref`.
    fn set_secret(&self, key_ref: &str, secret: &str) -> Result<(), SecretError>;

    /// Removes `key_ref`, returning `true` when an entry existed.
    fn delete_secret(&self, key_ref: &str) -> Result<bool, SecretError>;

    /// Lists stored reference ids (never secret values) in sorted order.
    fn list_refs(&self) -> Result<Vec<String>, SecretError>;
}

#[derive(Clone, Serialize, Deserialize)]
struct SecretsFile {
    version: u32,
    entries: BTreeMap<String, String>,
}

impl Default for SecretsFile {
    fn default() -> Self {
        Self {
            version: SECRETS_SCHEMA_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

/// Owner-only (`0600` on Unix) file-backed [`SecretStore`] kept outside bot
/// folders so exporting `<data_dir>/bots/<bot-id>/` never leaks credentials.
pub struct FileSecretStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl fmt::Debug for FileSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSecretStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl FileSecretStore {
    /// Creates a store rooted at `<data_dir>/bots-secrets.json`.
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            path: data_dir.as_ref().join(SECRETS_FILENAME),
            lock: Mutex::new(()),
        }
    }

    /// Creates a store backed by an explicit file path.
    pub fn at_path(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    /// Returns the on-disk path of the owner-only secrets file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_locked(&self) -> Result<SecretsFile, SecretError> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(SecretsFile::default()),
            Err(err) => Err(SecretError::Io(err)),
        }
    }

    fn write_locked(&self, doc: &SecretsFile) -> Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            fsx::create_private_dir(parent)?;
        }
        let mut encoded = serde_json::to_string_pretty(doc)?;
        encoded.push('\n');
        fsx::write_private(&self.path, encoded.as_bytes())?;
        Ok(())
    }
}

impl SecretStore for FileSecretStore {
    fn get_secret(&self, key_ref: &str) -> Result<Option<String>, SecretError> {
        validate_ref(key_ref)?;
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let doc = self.read_locked()?;
        Ok(doc.entries.get(key_ref).cloned())
    }

    fn set_secret(&self, key_ref: &str, secret: &str) -> Result<(), SecretError> {
        validate_ref(key_ref)?;
        if secret.is_empty() {
            return Err(SecretError::EmptySecret);
        }
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let mut doc = self.read_locked()?;
        doc.entries.insert(key_ref.to_string(), secret.to_string());
        self.write_locked(&doc)
    }

    fn delete_secret(&self, key_ref: &str) -> Result<bool, SecretError> {
        validate_ref(key_ref)?;
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let mut doc = self.read_locked()?;
        let removed = doc.entries.remove(key_ref).is_some();
        if removed {
            self.write_locked(&doc)?;
        }
        Ok(removed)
    }

    fn list_refs(&self) -> Result<Vec<String>, SecretError> {
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let doc = self.read_locked()?;
        Ok(doc.entries.keys().cloned().collect())
    }
}

/// Ephemeral in-memory [`SecretStore`] for tests and non-persistent runs.
#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<BTreeMap<String, String>>,
}

impl fmt::Debug for MemorySecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.entries.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("MemorySecretStore")
            .field("entry_count", &count)
            .finish()
    }
}

impl MemorySecretStore {
    /// Creates an empty in-memory secret store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn get_secret(&self, key_ref: &str) -> Result<Option<String>, SecretError> {
        validate_ref(key_ref)?;
        let map = self.entries.lock().map_err(|_| SecretError::LockPoisoned)?;
        Ok(map.get(key_ref).cloned())
    }

    fn set_secret(&self, key_ref: &str, secret: &str) -> Result<(), SecretError> {
        validate_ref(key_ref)?;
        if secret.is_empty() {
            return Err(SecretError::EmptySecret);
        }
        let mut map = self.entries.lock().map_err(|_| SecretError::LockPoisoned)?;
        map.insert(key_ref.to_string(), secret.to_string());
        Ok(())
    }

    fn delete_secret(&self, key_ref: &str) -> Result<bool, SecretError> {
        validate_ref(key_ref)?;
        let mut map = self.entries.lock().map_err(|_| SecretError::LockPoisoned)?;
        Ok(map.remove(key_ref).is_some())
    }

    fn list_refs(&self) -> Result<Vec<String>, SecretError> {
        let map = self.entries.lock().map_err(|_| SecretError::LockPoisoned)?;
        Ok(map.keys().cloned().collect())
    }
}

/// Filters out environment variables reserved for OpenRemote bot connector
/// credentials before spawning a child App process.
pub fn strip_bot_secret_env<'a, I>(vars: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    vars.into_iter()
        .filter(|(k, _)| {
            let upper = k.to_ascii_uppercase();
            !upper.starts_with("OPENREMOTE_BOT_SECRET")
                && !upper.starts_with("OPENREMOTE_BOT_TOKEN")
                && !upper.starts_with("OPENREMOTE_CONNECTOR_SECRET")
                && !upper.starts_with("OPENREMOTE_CONNECTOR_TOKEN")
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn validate_ref(key_ref: &str) -> Result<(), SecretError> {
    validate_keychain_ref("key_ref", key_ref)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn file_secret_store_round_trips_redacts_debug_and_rejects_raw_ref() {
        let tmp = TempDir::new().unwrap();
        let store = FileSecretStore::in_data_dir(tmp.path());

        assert_eq!(store.get_secret("openremote/bots/pr/slack").unwrap(), None);
        store
            .set_secret("openremote/bots/pr/slack", "xoxb-super-secret-value")
            .unwrap();
        assert_eq!(
            store.get_secret("openremote/bots/pr/slack").unwrap(),
            Some("xoxb-super-secret-value".to_string())
        );
        assert_eq!(
            store.list_refs().unwrap(),
            vec!["openremote/bots/pr/slack".to_string()]
        );

        // Debug output never contains secret values.
        let dbg = format!("{store:?}");
        assert!(!dbg.contains("xoxb-super-secret-value"));

        // Raw secret cannot be used as a reference key.
        assert!(matches!(
            store.set_secret("xoxb-123456-raw", "val"),
            Err(SecretError::InvalidRef(_))
        ));
        assert!(matches!(
            store.set_secret("openremote/bots/pr/empty", ""),
            Err(SecretError::EmptySecret)
        ));

        assert!(store.delete_secret("openremote/bots/pr/slack").unwrap());
        assert!(!store.delete_secret("openremote/bots/pr/slack").unwrap());
        assert!(store.list_refs().unwrap().is_empty());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn memory_secret_store_and_env_stripper() {
        let store = MemorySecretStore::new();
        store.set_secret("keychain:tg-1", "secret-token").unwrap();
        assert_eq!(
            store.get_secret("keychain:tg-1").unwrap().as_deref(),
            Some("secret-token")
        );
        assert!(!format!("{store:?}").contains("secret-token"));

        let kept = strip_bot_secret_env([
            ("PATH", "/usr/bin"),
            ("OPENREMOTE_BOT_TOKEN_SLACK", "xoxb-nope"),
            ("OPENREMOTE_CONNECTOR_SECRET_HOOK", "whsec_nope"),
            ("HOME", "/home/alice"),
        ]);
        assert_eq!(
            kept,
            vec![
                ("PATH".to_string(), "/usr/bin".to_string()),
                ("HOME".to_string(), "/home/alice".to_string()),
            ]
        );
    }
}
