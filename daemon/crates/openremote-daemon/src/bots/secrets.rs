//! Isolated encrypted secret storage keyed strictly by keychain reference id.
//!
//! Raw connector tokens never live inside `<data_dir>/bots/<bot-id>/connectors.json`
//! and are never exported into spawned App environments. On headless hosts or
//! when no platform keychain backend is plugged in, [`FileSecretStore`] encrypts
//! every secret value at rest using AES-256-GCM with a random 96-bit nonce per
//! entry and `key_ref` as associated authenticated data (AAD) inside an
//! owner-only (`0600` on Unix) file at `<data_dir>/bots-secrets.json`.
//!
//! Legacy v1 plaintext files are read transparently and automatically migrated
//! to v2 AES-256-GCM envelopes on the first write.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use openremote_bots::{BotError, now_ms, validate_keychain_ref};
use openremote_core::fsx;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

const SECRETS_SCHEMA_VERSION_V2: u32 = 2;
const SECRETS_CIPHER_NAME: &str = "aes-256-gcm";
const SECRETS_FILENAME: &str = "bots-secrets.json";
const VAULT_KEY_FILENAME: &str = "vault.key";
const SAVED_LOGINS_FILENAME: &str = "saved-logins.json";
const VAULT_CREDENTIALS_FILENAME: &str = "vault-credentials.json";
const MASTER_KEY_ENV: &str = "OPENREMOTE_KEY_ENCRYPTION_KEY";
const ENV_MODE_VAR: &str = "OPENREMOTE_ENV";
const MASTER_KEY_LEN: usize = 32;
const MIN_REDACTED_SECRET_LEN: usize = 4;

const SAMPLE_KEY_MARKERS: &[&str] = &[
    "changeme",
    "example",
    "sample",
    "replace",
    "test-key",
    "dev-key",
    "dummy",
    "default",
    "0123456789",
    "aaaaaaaa",
    "deadbeef",
];

/// Errors produced by a [`SecretStore`] or vault backend.
#[derive(Debug, Error)]
pub enum SecretError {
    #[error("invalid secret reference id: {0}")]
    InvalidRef(String),
    #[error("secret value cannot be empty")]
    EmptySecret,
    #[error("secret store lock poisoned")]
    LockPoisoned,
    #[error("master encryption key error: {0}")]
    MasterKey(String),
    #[error("vault cryptographic error: {0}")]
    Crypto(String),
    #[error("invalid vault input: {0}")]
    InvalidInput(String),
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
struct EncryptedEnvelope {
    nonce: String,
    ciphertext: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredSecretValue {
    Encrypted(EncryptedEnvelope),
    LegacyPlaintext(String),
}

#[derive(Clone, Serialize, Deserialize)]
struct SecretsFile {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cipher: Option<String>,
    #[serde(default)]
    entries: BTreeMap<String, StoredSecretValue>,
}

impl Default for SecretsFile {
    fn default() -> Self {
        Self {
            version: SECRETS_SCHEMA_VERSION_V2,
            cipher: Some(SECRETS_CIPHER_NAME.to_string()),
            entries: BTreeMap::new(),
        }
    }
}

/// Decodes a 32-byte base64 master key, refusing weak or obvious sample keys
/// when `env_mode` is `"production"`.
pub fn parse_master_key_base64(
    raw_b64: &str,
    env_mode: Option<&str>,
) -> Result<[u8; MASTER_KEY_LEN], SecretError> {
    let trimmed = raw_b64.trim();
    if trimmed.is_empty() {
        return Err(SecretError::MasterKey(
            "encryption key cannot be empty".to_string(),
        ));
    }
    let decoded = STANDARD
        .decode(trimmed)
        .or_else(|_| STANDARD_NO_PAD.decode(trimmed))
        .map_err(|err| SecretError::MasterKey(format!("invalid base64 master key: {err}")))?;
    if decoded.len() != MASTER_KEY_LEN {
        return Err(SecretError::MasterKey(format!(
            "master key must decode to {MASTER_KEY_LEN} bytes, got {}",
            decoded.len()
        )));
    }
    let mut key = [0u8; MASTER_KEY_LEN];
    key.copy_from_slice(&decoded);

    let is_production = env_mode
        .map(str::trim)
        .is_some_and(|m| m.eq_ignore_ascii_case("production"));
    if is_production && is_obvious_sample_key(trimmed, &key) {
        return Err(SecretError::MasterKey(
            "refusing obvious sample or low-entropy OPENREMOTE_KEY_ENCRYPTION_KEY in production"
                .to_string(),
        ));
    }
    Ok(key)
}

fn is_obvious_sample_key(raw_b64: &str, key: &[u8; MASTER_KEY_LEN]) -> bool {
    if key.iter().all(|&b| b == key[0]) {
        return true;
    }
    let lower_raw = raw_b64.to_ascii_lowercase();
    if SAMPLE_KEY_MARKERS.iter().any(|m| lower_raw.contains(m)) {
        return true;
    }
    if let Ok(utf8) = std::str::from_utf8(key) {
        let lower_utf8 = utf8.to_ascii_lowercase();
        if SAMPLE_KEY_MARKERS.iter().any(|m| lower_utf8.contains(m)) {
            return true;
        }
    }
    // Also reject sequential ascending bytes (0, 1, 2, ..., 31).
    key.iter()
        .enumerate()
        .all(|(idx, &b)| b == key[0].wrapping_add(idx as u8))
}

/// Resolves the 32-byte vault master key from explicit env values (or falls back
/// to reading/auto-generating `<key_path>` with `0600` owner-only permissions).
pub fn resolve_master_key_with(
    env_key: Option<&str>,
    env_mode: Option<&str>,
    key_path: &Path,
) -> Result<[u8; MASTER_KEY_LEN], SecretError> {
    if let Some(raw) = env_key.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_master_key_base64(raw, env_mode);
    }

    match fs::read_to_string(key_path) {
        Ok(existing) => parse_master_key_base64(&existing, env_mode),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let rng = SystemRandom::new();
            let mut key = [0u8; MASTER_KEY_LEN];
            rng.fill(&mut key)
                .map_err(|_| SecretError::Crypto("system CSPRNG failed".to_string()))?;
            if let Some(parent) = key_path.parent() {
                fsx::create_private_dir(parent)?;
            }
            let mut encoded = STANDARD.encode(key);
            encoded.push('\n');
            fsx::write_private(key_path, encoded.as_bytes())?;
            Ok(key)
        }
        Err(err) => Err(SecretError::Io(err)),
    }
}

fn resolve_master_key(key_path: &Path) -> Result<[u8; MASTER_KEY_LEN], SecretError> {
    let env_key = std::env::var(MASTER_KEY_ENV).ok();
    let env_mode = std::env::var(ENV_MODE_VAR).ok();
    resolve_master_key_with(env_key.as_deref(), env_mode.as_deref(), key_path)
}

fn encrypt_envelope(
    master_key: &[u8; MASTER_KEY_LEN],
    aad_bytes: &[u8],
    plaintext: &str,
) -> Result<EncryptedEnvelope, SecretError> {
    let unbound = UnboundKey::new(&AES_256_GCM, master_key)
        .map_err(|_| SecretError::Crypto("failed to initialize AES-256-GCM key".to_string()))?;
    let sealing_key = LessSafeKey::new(unbound);

    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| SecretError::Crypto("failed to generate AES-GCM nonce".to_string()))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let mut in_out = plaintext.as_bytes().to_vec();
    sealing_key
        .seal_in_place_append_tag(nonce, Aad::from(aad_bytes), &mut in_out)
        .map_err(|_| SecretError::Crypto("AES-256-GCM encryption failed".to_string()))?;

    Ok(EncryptedEnvelope {
        nonce: STANDARD.encode(nonce_bytes),
        ciphertext: STANDARD.encode(in_out),
    })
}

fn decrypt_envelope(
    master_key: &[u8; MASTER_KEY_LEN],
    aad_bytes: &[u8],
    envelope: &EncryptedEnvelope,
) -> Result<String, SecretError> {
    let unbound = UnboundKey::new(&AES_256_GCM, master_key)
        .map_err(|_| SecretError::Crypto("failed to initialize AES-256-GCM key".to_string()))?;
    let opening_key = LessSafeKey::new(unbound);

    let nonce_vec = STANDARD
        .decode(envelope.nonce.trim())
        .map_err(|err| SecretError::Crypto(format!("invalid base64 nonce: {err}")))?;
    let nonce_bytes: [u8; NONCE_LEN] = nonce_vec
        .try_into()
        .map_err(|_| SecretError::Crypto("invalid AES-GCM nonce length".to_string()))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let mut in_out = STANDARD
        .decode(envelope.ciphertext.trim())
        .map_err(|err| SecretError::Crypto(format!("invalid base64 ciphertext: {err}")))?;

    let plaintext = opening_key
        .open_in_place(nonce, Aad::from(aad_bytes), &mut in_out)
        .map_err(|_| {
            SecretError::Crypto(
                "AES-256-GCM decryption failed (wrong key, tampered data, or AAD mismatch)"
                    .to_string(),
            )
        })?;
    String::from_utf8(plaintext.to_vec())
        .map_err(|err| SecretError::Crypto(format!("decrypted secret is not valid UTF-8: {err}")))
}

/// Owner-only (`0600` on Unix) encrypted file-backed [`SecretStore`] kept
/// outside bot folders so exporting `<data_dir>/bots/<bot-id>/` never leaks
/// credentials.
pub struct FileSecretStore {
    path: PathBuf,
    key_path: PathBuf,
    lock: Mutex<()>,
}

impl fmt::Debug for FileSecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSecretStore")
            .field("path", &self.path)
            .field("key_path", &self.key_path)
            .finish_non_exhaustive()
    }
}

impl FileSecretStore {
    /// Creates an encrypted store rooted at `<data_dir>/bots-secrets.json`
    /// with master key fallback at `<data_dir>/vault.key`.
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref();
        Self {
            path: dir.join(SECRETS_FILENAME),
            key_path: dir.join(VAULT_KEY_FILENAME),
            lock: Mutex::new(()),
        }
    }

    /// Creates a store backed by an explicit file path (key stored alongside as `vault.key`).
    pub fn at_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let key_path = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(VAULT_KEY_FILENAME);
        Self {
            path,
            key_path,
            lock: Mutex::new(()),
        }
    }

    /// Returns the on-disk path of the owner-only secrets file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the fallback on-disk path of the owner-only vault key file.
    pub fn key_path(&self) -> &Path {
        &self.key_path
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

    /// Upgrades any legacy v1 plaintext entries in `doc` to AES-256-GCM envelopes.
    fn migrate_plaintext_entries(
        doc: &mut SecretsFile,
        master_key: &[u8; MASTER_KEY_LEN],
    ) -> Result<(), SecretError> {
        doc.version = SECRETS_SCHEMA_VERSION_V2;
        doc.cipher = Some(SECRETS_CIPHER_NAME.to_string());
        let keys: Vec<String> = doc.entries.keys().cloned().collect();
        for key_ref in keys {
            let plain_opt = match doc.entries.get(&key_ref) {
                Some(StoredSecretValue::LegacyPlaintext(plain)) => Some(plain.clone()),
                _ => None,
            };
            if let Some(plain) = plain_opt {
                let env = encrypt_envelope(master_key, key_ref.as_bytes(), &plain)?;
                doc.entries
                    .insert(key_ref, StoredSecretValue::Encrypted(env));
            }
        }
        Ok(())
    }
}

impl SecretStore for FileSecretStore {
    fn get_secret(&self, key_ref: &str) -> Result<Option<String>, SecretError> {
        validate_ref(key_ref)?;
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let doc = self.read_locked()?;
        let Some(stored) = doc.entries.get(key_ref) else {
            return Ok(None);
        };
        match stored {
            StoredSecretValue::LegacyPlaintext(plain) => Ok(Some(plain.clone())),
            StoredSecretValue::Encrypted(envelope) => {
                let master_key = resolve_master_key(&self.key_path)?;
                let plain = decrypt_envelope(&master_key, key_ref.as_bytes(), envelope)?;
                Ok(Some(plain))
            }
        }
    }

    fn set_secret(&self, key_ref: &str, secret: &str) -> Result<(), SecretError> {
        validate_ref(key_ref)?;
        if secret.is_empty() {
            return Err(SecretError::EmptySecret);
        }
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let master_key = resolve_master_key(&self.key_path)?;
        let mut doc = self.read_locked()?;
        Self::migrate_plaintext_entries(&mut doc, &master_key)?;
        let envelope = encrypt_envelope(&master_key, key_ref.as_bytes(), secret)?;
        doc.entries
            .insert(key_ref.to_string(), StoredSecretValue::Encrypted(envelope));
        self.write_locked(&doc)
    }

    fn delete_secret(&self, key_ref: &str) -> Result<bool, SecretError> {
        validate_ref(key_ref)?;
        let _guard = self.lock.lock().map_err(|_| SecretError::LockPoisoned)?;
        let mut doc = self.read_locked()?;
        let removed = doc.entries.remove(key_ref).is_some();
        if removed {
            let master_key = resolve_master_key(&self.key_path)?;
            Self::migrate_plaintext_entries(&mut doc, &master_key)?;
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

// ---- Encrypted Website Saved Logins Vault ----

/// Public metadata summary for one saved website login.
/// Never carries the plaintext password over HTTP or logs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SavedLoginSummary {
    pub id: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub username_hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedLoginRecord {
    id: String,
    origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    username_hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bot_id: Option<String>,
    username_enc: EncryptedEnvelope,
    password_enc: EncryptedEnvelope,
    created_at_ms: i64,
    updated_at_ms: i64,
}

impl SavedLoginRecord {
    fn summary(&self) -> SavedLoginSummary {
        SavedLoginSummary {
            id: self.id.clone(),
            origin: self.origin.clone(),
            label: self.label.clone(),
            username_hint: self.username_hint.clone(),
            bot_id: self.bot_id.clone(),
            created_at_ms: self.created_at_ms,
            updated_at_ms: self.updated_at_ms,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct SavedLoginsFile {
    version: u32,
    #[serde(default)]
    logins: Vec<SavedLoginRecord>,
}

/// Encrypted AES-256-GCM store for saved website logins at `<data_dir>/saved-logins.json`.
#[derive(Clone)]
pub struct SavedLoginStore {
    path: PathBuf,
    key_path: PathBuf,
}

impl fmt::Debug for SavedLoginStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedLoginStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl SavedLoginStore {
    /// Creates a saved-logins vault rooted under `data_dir`.
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref();
        Self {
            path: dir.join(SAVED_LOGINS_FILENAME),
            key_path: dir.join(VAULT_KEY_FILENAME),
        }
    }

    fn load(&self) -> Result<SavedLoginsFile, SecretError> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(SavedLoginsFile {
                version: SECRETS_SCHEMA_VERSION_V2,
                logins: Vec::new(),
            }),
            Err(err) => Err(SecretError::Io(err)),
        }
    }

    fn save(&self, file: &SavedLoginsFile) -> Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            fsx::create_private_dir(parent)?;
        }
        let mut encoded = serde_json::to_string_pretty(file)?;
        encoded.push('\n');
        fsx::write_private(&self.path, encoded.as_bytes())?;
        Ok(())
    }

    /// Lists saved login summaries (strictly without plaintext passwords).
    pub fn list(&self) -> Result<Vec<SavedLoginSummary>, SecretError> {
        let file = self.load()?;
        Ok(file.logins.iter().map(SavedLoginRecord::summary).collect())
    }

    /// Encrypts and saves one website login entry.
    pub fn save_login(
        &self,
        origin: &str,
        username: &str,
        password: &str,
        label: Option<String>,
        bot_id: Option<String>,
    ) -> Result<SavedLoginSummary, SecretError> {
        let clean_origin = origin.trim();
        let clean_user = username.trim();
        if clean_origin.is_empty() {
            return Err(SecretError::InvalidInput(
                "origin cannot be empty".to_string(),
            ));
        }
        if clean_user.is_empty() {
            return Err(SecretError::InvalidInput(
                "username cannot be empty".to_string(),
            ));
        }
        if password.is_empty() {
            return Err(SecretError::EmptySecret);
        }

        let master_key = resolve_master_key(&self.key_path)?;
        let id = format!("login-{}", Uuid::new_v4().simple());
        let user_aad = format!("login:{id}:username");
        let pass_aad = format!("login:{id}:password");
        let username_enc = encrypt_envelope(&master_key, user_aad.as_bytes(), clean_user)?;
        let password_enc = encrypt_envelope(&master_key, pass_aad.as_bytes(), password)?;
        let now = now_ms();

        let record = SavedLoginRecord {
            id,
            origin: clean_origin.to_string(),
            label: label
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            username_hint: mask_username_hint(clean_user),
            bot_id,
            username_enc,
            password_enc,
            created_at_ms: now,
            updated_at_ms: now,
        };
        let summary = record.summary();

        let mut file = self.load()?;
        file.version = SECRETS_SCHEMA_VERSION_V2;
        file.logins.push(record);
        self.save(&file)?;
        Ok(summary)
    }

    /// Deletes a saved login by id, returning `true` when an entry was removed.
    pub fn delete(&self, id: &str) -> Result<bool, SecretError> {
        let mut file = self.load()?;
        let before = file.logins.len();
        file.logins.retain(|item| item.id != id);
        let removed = file.logins.len() != before;
        if removed {
            self.save(&file)?;
        }
        Ok(removed)
    }

    /// Decrypts `(username, password)` for daemon-internal browser fill use only.
    /// Never expose this return value from an HTTP handler.
    pub fn resolve_internal(&self, id: &str) -> Result<Option<(String, String)>, SecretError> {
        let file = self.load()?;
        let Some(rec) = file.logins.iter().find(|item| item.id == id) else {
            return Ok(None);
        };
        let master_key = resolve_master_key(&self.key_path)?;
        let user_aad = format!("login:{id}:username");
        let pass_aad = format!("login:{id}:password");
        let username = decrypt_envelope(&master_key, user_aad.as_bytes(), &rec.username_enc)?;
        let password = decrypt_envelope(&master_key, pass_aad.as_bytes(), &rec.password_enc)?;
        Ok(Some((username, password)))
    }
}

fn mask_username_hint(username: &str) -> String {
    if let Some((local, domain)) = username.split_once('@') {
        let prefix: String = local.chars().take(2).collect();
        return format!("{prefix}***@{domain}");
    }
    let chars: Vec<char> = username.chars().collect();
    if chars.len() <= 2 {
        "***".to_string()
    } else {
        let prefix: String = chars.iter().take(2).collect();
        format!("{prefix}***")
    }
}

// ---- Non-secret Vault Credential Metadata Catalog ----

/// Non-secret metadata for a credential reference stored in the vault.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VaultCredentialMeta {
    pub key_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at_ms: Option<i64>,
}

/// Persistent non-secret metadata index for `/vault/credentials`.
#[derive(Clone, Debug)]
pub struct VaultCredentialStore {
    path: PathBuf,
}

impl VaultCredentialStore {
    pub fn in_data_dir(data_dir: impl AsRef<Path>) -> Self {
        Self {
            path: data_dir.as_ref().join(VAULT_CREDENTIALS_FILENAME),
        }
    }

    fn load(&self) -> Result<Vec<VaultCredentialMeta>, SecretError> {
        match fs::read_to_string(&self.path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(SecretError::Io(err)),
        }
    }

    fn save(&self, items: &[VaultCredentialMeta]) -> Result<(), SecretError> {
        if let Some(parent) = self.path.parent() {
            fsx::create_private_dir(parent)?;
        }
        let mut encoded = serde_json::to_string_pretty(items)?;
        encoded.push('\n');
        fsx::write_private(&self.path, encoded.as_bytes())?;
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<VaultCredentialMeta>, SecretError> {
        self.load()
    }

    pub fn upsert(
        &self,
        key_ref: &str,
        label: Option<String>,
        provider: Option<String>,
        bot_id: Option<String>,
    ) -> Result<VaultCredentialMeta, SecretError> {
        validate_ref(key_ref)?;
        let now = now_ms();
        let mut items = self.load()?;
        if let Some(existing) = items.iter_mut().find(|m| m.key_ref == key_ref) {
            if label.is_some() {
                existing.label = label;
            }
            if provider.is_some() {
                existing.provider = provider;
            }
            if bot_id.is_some() {
                existing.bot_id = bot_id;
            }
            existing.updated_at_ms = now;
            existing.revoked_at_ms = None;
            let out = existing.clone();
            self.save(&items)?;
            return Ok(out);
        }
        let meta = VaultCredentialMeta {
            key_ref: key_ref.to_string(),
            label,
            provider,
            bot_id,
            created_at_ms: now,
            updated_at_ms: now,
            revoked_at_ms: None,
        };
        items.push(meta.clone());
        self.save(&items)?;
        Ok(meta)
    }

    pub fn mark_revoked(&self, key_ref: &str) -> Result<bool, SecretError> {
        let mut items = self.load()?;
        let now = now_ms();
        let mut found = false;
        for item in &mut items {
            if item.key_ref == key_ref {
                item.revoked_at_ms = Some(now);
                item.updated_at_ms = now;
                found = true;
            }
        }
        if found {
            self.save(&items)?;
        }
        Ok(found)
    }
}

// ---- Runtime Secret Redactor ----

/// Thread-safe redactor that strips registered raw secret values from strings
/// before they are written to logs, audit summaries, or model transcripts.
#[derive(Default)]
pub struct SecretRedactor {
    secrets: Mutex<BTreeSet<String>>,
}

impl fmt::Debug for SecretRedactor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.secrets.lock().map(|s| s.len()).unwrap_or(0);
        f.debug_struct("SecretRedactor")
            .field("registered_count", &count)
            .finish()
    }
}

impl SecretRedactor {
    /// Creates an empty secret redactor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one secret value for stripping (values shorter than 4 chars are ignored).
    pub fn register(&self, secret: impl AsRef<str>) {
        let trimmed = secret.as_ref().trim();
        if trimmed.len() < MIN_REDACTED_SECRET_LEN {
            return;
        }
        if let Ok(mut guard) = self.secrets.lock() {
            guard.insert(trimmed.to_string());
        }
    }

    /// Removes one previously registered secret value.
    pub fn unregister(&self, secret: &str) {
        if let Ok(mut guard) = self.secrets.lock() {
            guard.remove(secret.trim());
        }
    }

    /// Loads every secret currently in `store` into this redactor.
    pub fn register_from_store(&self, store: &dyn SecretStore) -> Result<usize, SecretError> {
        let refs = store.list_refs()?;
        let mut count = 0usize;
        for key_ref in refs {
            if let Some(val) = store.get_secret(&key_ref)? {
                self.register(&val);
                count += 1;
            }
        }
        Ok(count)
    }

    /// Replaces every registered secret occurrence in `input` with `[REDACTED]`,
    /// applying longest matches first so overlapping prefixes are scrubbed cleanly.
    pub fn redact(&self, input: &str) -> String {
        let mut needles: Vec<String> = match self.secrets.lock() {
            Ok(guard) => guard.iter().cloned().collect(),
            Err(_) => return input.to_string(),
        };
        if needles.is_empty() {
            return input.to_string();
        }
        needles.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        let mut out = input.to_string();
        for needle in needles {
            if out.contains(&needle) {
                out = out.replace(&needle, "[REDACTED]");
            }
        }
        out
    }

    /// `redact` for every text in a JSON value, names of fields included.
    pub fn redact_value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.redact(text)),
            Value::Array(items) => items.iter().map(|item| self.redact_value(item)).collect(),
            Value::Object(fields) => fields
                .iter()
                .map(|(name, item)| (self.redact(name), self.redact_value(item)))
                .collect(),
            other => other.clone(),
        }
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
                && upper != MASTER_KEY_ENV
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

        // On-disk file is AES-256-GCM encrypted and NEVER contains plaintext secret.
        let disk_raw = fs::read_to_string(store.path()).unwrap();
        assert!(!disk_raw.contains("xoxb-super-secret-value"));
        assert!(disk_raw.contains("\"version\": 2"));
        assert!(disk_raw.contains("aes-256-gcm"));
        assert!(store.key_path().is_file());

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
            let key_mode = fs::metadata(store.key_path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(key_mode, 0o600);
        }
    }

    #[test]
    fn legacy_v1_plaintext_reads_and_auto_migrates_to_v2_encrypted_on_write() {
        let tmp = TempDir::new().unwrap();
        let store = FileSecretStore::in_data_dir(tmp.path());

        // Seed legacy v1 plaintext JSON file directly.
        fs::write(
            store.path(),
            r#"{
  "version": 1,
  "entries": {
    "keychain:legacy-slack": "xoxb-legacy-plaintext-token"
  }
}
"#,
        )
        .unwrap();

        // Transparent read before migration succeeds.
        assert_eq!(
            store
                .get_secret("keychain:legacy-slack")
                .unwrap()
                .as_deref(),
            Some("xoxb-legacy-plaintext-token")
        );

        // First write migrates both old and new entries to encrypted v2 envelopes.
        store
            .set_secret("keychain:new-hook", "whsec_fresh_secret")
            .unwrap();
        let disk_raw = fs::read_to_string(store.path()).unwrap();
        assert!(!disk_raw.contains("xoxb-legacy-plaintext-token"));
        assert!(!disk_raw.contains("whsec_fresh_secret"));
        assert!(disk_raw.contains("\"version\": 2"));

        // Both entries decrypt cleanly after migration.
        assert_eq!(
            store
                .get_secret("keychain:legacy-slack")
                .unwrap()
                .as_deref(),
            Some("xoxb-legacy-plaintext-token")
        );
        assert_eq!(
            store.get_secret("keychain:new-hook").unwrap().as_deref(),
            Some("whsec_fresh_secret")
        );
    }

    #[test]
    fn aad_binding_prevents_swapping_encrypted_envelopes_between_refs() {
        let tmp = TempDir::new().unwrap();
        let store = FileSecretStore::in_data_dir(tmp.path());
        store.set_secret("keychain:alpha", "secret-alpha").unwrap();
        store.set_secret("keychain:beta", "secret-beta").unwrap();

        // Swap ciphertext envelopes in the file on disk.
        let mut doc: SecretsFile =
            serde_json::from_str(&fs::read_to_string(store.path()).unwrap()).unwrap();
        let a = doc.entries.get("keychain:alpha").unwrap().clone();
        let b = doc.entries.get("keychain:beta").unwrap().clone();
        doc.entries.insert("keychain:alpha".to_string(), b);
        doc.entries.insert("keychain:beta".to_string(), a);
        fs::write(store.path(), serde_json::to_string_pretty(&doc).unwrap()).unwrap();

        // Decryption fails due to AAD mismatch.
        assert!(matches!(
            store.get_secret("keychain:alpha"),
            Err(SecretError::Crypto(_))
        ));
    }

    #[test]
    fn production_env_refuses_obvious_sample_master_keys() {
        let zero_b64 = STANDARD.encode([0u8; 32]);
        assert!(matches!(
            parse_master_key_base64(&zero_b64, Some("production")),
            Err(SecretError::MasterKey(_))
        ));
        let sample_b64 = STANDARD.encode(b"changeme-example-key-0123456789!");
        assert!(matches!(
            parse_master_key_base64(&sample_b64, Some("production")),
            Err(SecretError::MasterKey(_))
        ));
        // Non-production accepts test keys.
        assert!(parse_master_key_base64(&sample_b64, Some("development")).is_ok());

        // High-entropy random key succeeds in production.
        let rng = SystemRandom::new();
        let mut good = [0u8; 32];
        rng.fill(&mut good).unwrap();
        let good_b64 = STANDARD.encode(good);
        assert_eq!(
            parse_master_key_base64(&good_b64, Some("production")).unwrap(),
            good
        );
    }

    #[test]
    fn saved_login_store_encrypts_and_never_leaks_plaintext_in_summaries() {
        let tmp = TempDir::new().unwrap();
        let logins = SavedLoginStore::in_data_dir(tmp.path());

        let summary = logins
            .save_login(
                "https://portal.example.com",
                "alice@example.com",
                "hunter2-ultra-secret!",
                Some("Work Portal".to_string()),
                Some("ops-bot".to_string()),
            )
            .unwrap();
        assert_eq!(summary.origin, "https://portal.example.com");
        assert_eq!(summary.username_hint, "al***@example.com");

        // Serialized summary and on-disk vault file never contain plaintext password.
        let summary_json = serde_json::to_string(&summary).unwrap();
        assert!(!summary_json.contains("hunter2-ultra-secret!"));
        let disk_raw = fs::read_to_string(tmp.path().join(SAVED_LOGINS_FILENAME)).unwrap();
        assert!(!disk_raw.contains("hunter2-ultra-secret!"));
        assert!(!disk_raw.contains("alice@example.com"));

        // Internal resolution round-trips username and password.
        let resolved = logins.resolve_internal(&summary.id).unwrap().unwrap();
        assert_eq!(
            resolved,
            (
                "alice@example.com".to_string(),
                "hunter2-ultra-secret!".to_string()
            )
        );
        assert_eq!(logins.list().unwrap().len(), 1);
        assert!(logins.delete(&summary.id).unwrap());
        assert!(logins.list().unwrap().is_empty());
    }

    #[test]
    fn a_secret_is_stripped_wherever_it_sits_in_a_json_value() {
        let redactor = SecretRedactor::new();
        redactor.register("hunter2-secret");
        let value = serde_json::json!({
            "url": "https://example.test/?key=hunter2-secret",
            "list": [1, {"hunter2-secret": "a \"hunter2-secret\""}],
        });
        let shown = redactor.redact_value(&value).to_string();
        assert!(!shown.contains("hunter2-secret"), "{shown}");
        assert_eq!(shown.matches("[REDACTED]").count(), 3, "{shown}");
        assert!(shown.contains("https://example.test/?key="), "{shown}");
    }

    #[test]
    fn secret_redactor_strips_secrets_and_never_leaks_in_debug() {
        let redactor = SecretRedactor::new();
        redactor.register("tok_short");
        redactor.register("tok_short_and_longer_value");
        assert!(!format!("{redactor:?}").contains("tok_short"));

        let cleaned =
            redactor.redact("Authorization: Bearer tok_short_and_longer_value and tok_short");
        assert_eq!(cleaned, "Authorization: Bearer [REDACTED] and [REDACTED]");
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
            ("OPENREMOTE_KEY_ENCRYPTION_KEY", "secret-master-key"),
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
