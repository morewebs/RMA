//! Versioned chat teleport bundles, bounded archive packing/unpacking,
//! SHA-256 integrity checks, source freeze state machine, and target preflight.
//!
//! Teleport moves a live coding chat and its uncommitted working-tree state
//! from one device to another without leaving both copies active and diverging.
//! Archives enforce strict path and size ceilings before any file touches disk.

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use openremote_core::SessionId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Current wire version of [`TeleportBundle`].
pub const BUNDLE_VERSION: u32 = 1;

/// Default ceiling on total uncompressed payload bytes unpacked from a single
/// gzip or `.tar.gz` archive (64 MiB).
pub const DEFAULT_MAX_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

/// Default ceiling on a single regular file packed into or extracted from a tar
/// archive (32 MiB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Default ceiling on entry count inside a tar archive.
pub const DEFAULT_MAX_ARCHIVE_ENTRIES: usize = 10_000;

/// Strict limits enforced while packing or unpacking teleport archives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveLimits {
    pub max_uncompressed_bytes: u64,
    pub max_file_bytes: u64,
    pub max_entries: usize,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_uncompressed_bytes: DEFAULT_MAX_UNCOMPRESSED_BYTES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_entries: DEFAULT_MAX_ARCHIVE_ENTRIES,
        }
    }
}

#[derive(Debug, Error)]
pub enum TeleportError {
    #[error("unsupported teleport bundle version {0} (expected {BUNDLE_VERSION})")]
    UnsupportedVersion(u32),
    #[error("invalid git base commit sha: {0}")]
    InvalidGitSha(String),
    #[error("bundle integrity check failed (expected {expected}, computed {actual})")]
    IntegrityMismatch { expected: String, actual: String },
    #[error("archive exceeds maximum uncompressed size of {limit} bytes")]
    ArchiveTooLarge { limit: u64 },
    #[error("archive entry '{path}' exceeds single-file limit of {limit} bytes")]
    EntryTooLarge { path: String, limit: u64 },
    #[error("archive exceeds maximum entry count of {limit}")]
    TooManyEntries { limit: usize },
    #[error("unsafe archive path rejected: {0}")]
    UnsafeArchivePath(String),
    #[error("unsupported archive entry type for '{path}': {kind}")]
    UnsupportedEntryType { path: String, kind: String },
    #[error("invalid teleport state transition from {from:?} to {to:?}")]
    InvalidStateTransition {
        from: TeleportState,
        to: TeleportState,
    },
    #[error("destination path traverses a symlink: {0}")]
    SymlinkEscape(PathBuf),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Portable, integrity-checked snapshot of a chat's metadata, tracked git diff,
/// untracked non-ignored files, and optional native App session archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeleportBundle {
    pub version: u32,
    pub chat_id: SessionId,
    pub harness_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    pub git_base_sha: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_patch_gz: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untracked_tar_gz: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_session_archive_gz: Option<Vec<u8>>,
    pub bundle_sha256: String,
}

/// Whether `sha` is a valid 40-char SHA-1 or 64-char SHA-256 hex object id.
pub fn is_valid_git_sha(sha: &str) -> bool {
    (sha.len() == 40 || sha.len() == 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn update_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn update_opt_bytes(hasher: &mut Sha256, value: Option<&[u8]>) {
    match value {
        None => hasher.update([0u8]),
        Some(bytes) => {
            hasher.update([1u8]);
            update_len_prefixed(hasher, bytes);
        }
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

impl TeleportBundle {
    /// Compute the deterministic domain-separated SHA-256 digest over every
    /// bundle field except `bundle_sha256`.
    pub fn compute_sha256(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"openremote.teleport.bundle.v1\0");
        hasher.update(self.version.to_le_bytes());
        update_len_prefixed(&mut hasher, self.chat_id.to_string().as_bytes());
        update_len_prefixed(&mut hasher, self.harness_id.as_bytes());
        update_opt_bytes(&mut hasher, self.model.as_deref().map(str::as_bytes));
        update_opt_bytes(&mut hasher, self.effort.as_deref().map(str::as_bytes));
        update_opt_bytes(
            &mut hasher,
            self.permission_mode.as_deref().map(str::as_bytes),
        );
        update_len_prefixed(&mut hasher, self.git_base_sha.as_bytes());
        update_opt_bytes(&mut hasher, self.git_branch.as_deref().map(str::as_bytes));
        update_opt_bytes(&mut hasher, self.git_patch_gz.as_deref());
        update_opt_bytes(&mut hasher, self.untracked_tar_gz.as_deref());
        update_opt_bytes(&mut hasher, self.native_session_archive_gz.as_deref());
        hex_digest(&hasher.finalize())
    }

    /// Populate `bundle_sha256` from the current contents after validating
    /// `version` and `git_base_sha`.
    pub fn seal(&mut self) -> Result<(), TeleportError> {
        if self.version != BUNDLE_VERSION {
            return Err(TeleportError::UnsupportedVersion(self.version));
        }
        if !is_valid_git_sha(&self.git_base_sha) {
            return Err(TeleportError::InvalidGitSha(self.git_base_sha.clone()));
        }
        self.bundle_sha256 = self.compute_sha256();
        Ok(())
    }

    /// Verify version, base commit SHA format, and constant-time SHA-256 digest.
    pub fn verify_integrity(&self) -> Result<(), TeleportError> {
        if self.version != BUNDLE_VERSION {
            return Err(TeleportError::UnsupportedVersion(self.version));
        }
        if !is_valid_git_sha(&self.git_base_sha) {
            return Err(TeleportError::InvalidGitSha(self.git_base_sha.clone()));
        }
        let actual = self.compute_sha256();
        if !openremote_core::same_secret(&actual, &self.bundle_sha256) {
            return Err(TeleportError::IntegrityMismatch {
                expected: self.bundle_sha256.clone(),
                actual,
            });
        }
        Ok(())
    }
}

fn is_windows_reserved_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validate a relative path carried inside a tar archive before reading or
/// writing it.
///
/// Rejects NUL bytes, absolute paths, Windows drive/ADS colons, reserved
/// device names, trailing dots or spaces, backslashes, `.` and `..` traversal
/// components, and any `.git` segment (case-insensitive).
pub fn validate_archive_path(raw: &str) -> Result<PathBuf, TeleportError> {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || raw.contains('\\')
        || raw.contains(':')
    {
        return Err(TeleportError::UnsafeArchivePath(raw.to_string()));
    }
    // Strip a single trailing slash for directory entries in tar headers.
    let trimmed = raw.strip_suffix('/').unwrap_or(raw);
    if trimmed.is_empty() {
        return Err(TeleportError::UnsafeArchivePath(raw.to_string()));
    }
    let mut clean = PathBuf::new();
    for segment in trimmed.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.ends_with('.')
            || segment.ends_with(' ')
            || segment.eq_ignore_ascii_case(".git")
            || is_windows_reserved_device_name(segment)
        {
            return Err(TeleportError::UnsafeArchivePath(raw.to_string()));
        }
        let mut comps = Path::new(segment).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(part)), None) => clean.push(part),
            _ => return Err(TeleportError::UnsafeArchivePath(raw.to_string())),
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(TeleportError::UnsafeArchivePath(raw.to_string()));
    }
    Ok(clean)
}

fn path_to_tar_slash(rel: &Path) -> Result<String, TeleportError> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| TeleportError::UnsafeArchivePath(rel.display().to_string()))?;
                parts.push(s);
            }
            _ => return Err(TeleportError::UnsafeArchivePath(rel.display().to_string())),
        }
    }
    let joined = parts.join("/");
    validate_archive_path(&joined)?;
    Ok(joined)
}

/// Compress `raw` bytes with gzip.
pub fn gzip_compress(raw: &[u8]) -> Result<Vec<u8>, TeleportError> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(raw)?;
    Ok(encoder.finish()?)
}

/// Decompress gzip bytes while enforcing an upper bound on uncompressed output
/// size so compressed bombs cannot exhaust memory.
pub fn gzip_decompress_bounded(gz: &[u8], max_bytes: u64) -> Result<Vec<u8>, TeleportError> {
    let decoder = GzDecoder::new(gz);
    let mut out = Vec::new();
    let cap = max_bytes.saturating_add(1);
    decoder.take(cap).read_to_end(&mut out)?;
    if (out.len() as u64) > max_bytes {
        return Err(TeleportError::ArchiveTooLarge { limit: max_bytes });
    }
    Ok(out)
}

/// Pack a list of repository-relative regular files under `root` into a
/// `.tar.gz` byte buffer, enforcing [`ArchiveLimits`] and rejecting symlinks,
/// traversal paths, and `.git/` entries.
pub fn pack_tar_gz(
    root: &Path,
    relative_paths: &[PathBuf],
    limits: &ArchiveLimits,
) -> Result<Vec<u8>, TeleportError> {
    if relative_paths.len() > limits.max_entries {
        return Err(TeleportError::TooManyEntries {
            limit: limits.max_entries,
        });
    }
    let mut entries = Vec::with_capacity(relative_paths.len());
    let mut total_bytes: u64 = 0;
    for rel in relative_paths {
        let tar_path = path_to_tar_slash(rel)?;
        let abs = root.join(rel);
        let meta = std::fs::symlink_metadata(&abs)?;
        if meta.file_type().is_symlink() {
            return Err(TeleportError::UnsupportedEntryType {
                path: tar_path,
                kind: "symlink".into(),
            });
        }
        if !meta.is_file() {
            return Err(TeleportError::UnsupportedEntryType {
                path: tar_path,
                kind: "non-regular file".into(),
            });
        }
        let file = std::fs::File::open(&abs)?;
        let mut data = Vec::new();
        let file_cap = limits.max_file_bytes.saturating_add(1);
        file.take(file_cap).read_to_end(&mut data)?;
        if (data.len() as u64) > limits.max_file_bytes {
            return Err(TeleportError::EntryTooLarge {
                path: tar_path,
                limit: limits.max_file_bytes,
            });
        }
        total_bytes = total_bytes.saturating_add(data.len() as u64);
        if total_bytes > limits.max_uncompressed_bytes {
            return Err(TeleportError::ArchiveTooLarge {
                limit: limits.max_uncompressed_bytes,
            });
        }
        entries.push((tar_path, data));
    }
    pack_tar_gz_from_entries(&entries, limits)
}

/// Pack validated `(relative_slash_path, file_bytes)` pairs into a `.tar.gz`
/// archive, enforcing [`ArchiveLimits`].
pub fn pack_tar_gz_from_entries(
    entries: &[(String, Vec<u8>)],
    limits: &ArchiveLimits,
) -> Result<Vec<u8>, TeleportError> {
    if entries.len() > limits.max_entries {
        return Err(TeleportError::TooManyEntries {
            limit: limits.max_entries,
        });
    }
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let mut total_bytes: u64 = 0;

    for (raw_path, bytes) in entries {
        validate_archive_path(raw_path)?;
        if (bytes.len() as u64) > limits.max_file_bytes {
            return Err(TeleportError::EntryTooLarge {
                path: raw_path.clone(),
                limit: limits.max_file_bytes,
            });
        }
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        if total_bytes > limits.max_uncompressed_bytes {
            return Err(TeleportError::ArchiveTooLarge {
                limit: limits.max_uncompressed_bytes,
            });
        }
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        builder.append_data(&mut header, raw_path, bytes.as_slice())?;
    }

    let encoder = builder.into_inner()?;
    Ok(encoder.finish()?)
}

/// Decoded and validated entry extracted from a `.tar.gz` archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidatedTarEntry {
    Directory(PathBuf),
    File { path: PathBuf, bytes: Vec<u8> },
}

/// Inspect, validate, and decode a `.tar.gz` archive completely in memory under
/// [`ArchiveLimits`] before anything touches disk.
///
/// Rejects:
/// - decompressed stream or total file payload exceeding `max_uncompressed_bytes`
/// - any single file exceeding `max_file_bytes`
/// - entry count exceeding `max_entries`
/// - symlinks, hardlinks, character/block devices, FIFOs, or any non-regular/dir entry
/// - absolute paths, `..`, `.`, backslashes, NUL bytes, non-UTF-8 paths, and `.git/` paths
pub fn inspect_tar_gz_entries(
    tar_gz: &[u8],
    limits: &ArchiveLimits,
) -> Result<Vec<ValidatedTarEntry>, TeleportError> {
    // Bound raw tar bytes (headers + padding + payloads) so a malicious stream
    // full of padding or headers cannot allocate unbounded memory.
    let tar_overhead = (limits.max_entries as u64)
        .saturating_add(4)
        .saturating_mul(1024);
    let stream_cap = limits.max_uncompressed_bytes.saturating_add(tar_overhead);
    let raw_tar = gzip_decompress_bounded(tar_gz, stream_cap)?;

    let mut archive = tar::Archive::new(std::io::Cursor::new(raw_tar));
    let mut decoded = Vec::new();
    let mut seen_files_lower = std::collections::HashSet::new();
    let mut entry_count: usize = 0;
    let mut total_file_bytes: u64 = 0;

    for next in archive.entries()? {
        let mut entry = next?;
        entry_count = entry_count.saturating_add(1);
        if entry_count > limits.max_entries {
            return Err(TeleportError::TooManyEntries {
                limit: limits.max_entries,
            });
        }

        let path_str = {
            let path_bytes = entry.path_bytes();
            std::str::from_utf8(&path_bytes)
                .map(str::to_string)
                .map_err(|_| {
                    TeleportError::UnsafeArchivePath(
                        String::from_utf8_lossy(&path_bytes).into_owned(),
                    )
                })?
        };
        let rel = validate_archive_path(&path_str)?;

        let entry_type = entry.header().entry_type();
        match entry_type {
            tar::EntryType::Directory => {
                decoded.push(ValidatedTarEntry::Directory(rel));
            }
            tar::EntryType::Regular => {
                let fold_key = path_str.trim_end_matches('/').to_ascii_lowercase();
                if !seen_files_lower.insert(fold_key) {
                    return Err(TeleportError::UnsafeArchivePath(path_str));
                }
                if entry.size() > limits.max_file_bytes {
                    return Err(TeleportError::EntryTooLarge {
                        path: path_str,
                        limit: limits.max_file_bytes,
                    });
                }
                let mut bytes = Vec::new();
                let read_cap = limits.max_file_bytes.saturating_add(1);
                (&mut entry).take(read_cap).read_to_end(&mut bytes)?;
                if (bytes.len() as u64) > limits.max_file_bytes {
                    return Err(TeleportError::EntryTooLarge {
                        path: path_str,
                        limit: limits.max_file_bytes,
                    });
                }
                total_file_bytes = total_file_bytes.saturating_add(bytes.len() as u64);
                if total_file_bytes > limits.max_uncompressed_bytes {
                    return Err(TeleportError::ArchiveTooLarge {
                        limit: limits.max_uncompressed_bytes,
                    });
                }
                decoded.push(ValidatedTarEntry::File { path: rel, bytes });
            }
            other => {
                return Err(TeleportError::UnsupportedEntryType {
                    path: path_str,
                    kind: describe_entry_type(other).to_string(),
                });
            }
        }
    }

    Ok(decoded)
}

fn describe_entry_type(kind: tar::EntryType) -> &'static str {
    match kind {
        tar::EntryType::Symlink => "symlink",
        tar::EntryType::Link => "hardlink",
        tar::EntryType::Char => "char device",
        tar::EntryType::Block => "block device",
        tar::EntryType::Fifo => "fifo",
        _ => "unsupported entry",
    }
}

fn ensure_no_symlink_components(dest: &Path, rel: &Path) -> Result<(), TeleportError> {
    match std::fs::symlink_metadata(dest) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(TeleportError::SymlinkEscape(dest.to_path_buf()));
        }
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(TeleportError::Io(err)),
    }
    let mut cursor = dest.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(part) = comp else {
            return Err(TeleportError::UnsafeArchivePath(rel.display().to_string()));
        };
        cursor.push(part);
        match std::fs::symlink_metadata(&cursor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(TeleportError::SymlinkEscape(cursor));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(err) => return Err(TeleportError::Io(err)),
        }
    }
    Ok(())
}

/// Safely unpack a `.tar.gz` archive into `dest`.
///
/// Every entry is validated in memory first (size caps, entry types, path
/// safety) so a malformed archive leaves zero partial writes on disk.
pub fn unpack_tar_gz_safe(
    tar_gz: &[u8],
    dest: &Path,
    limits: &ArchiveLimits,
) -> Result<Vec<PathBuf>, TeleportError> {
    let entries = inspect_tar_gz_entries(tar_gz, limits)?;
    std::fs::create_dir_all(dest)?;

    let mut written = Vec::new();
    for entry in entries {
        match entry {
            ValidatedTarEntry::Directory(rel) => {
                ensure_no_symlink_components(dest, &rel)?;
                std::fs::create_dir_all(dest.join(&rel))?;
            }
            ValidatedTarEntry::File { path: rel, bytes } => {
                ensure_no_symlink_components(dest, &rel)?;
                let target = dest.join(&rel);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, &bytes)?;
                written.push(rel);
            }
        }
    }
    Ok(written)
}

/// Lifecycle state of a source chat during teleport so source and target never
/// diverge concurrently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeleportState {
    #[default]
    Active,
    Freezing,
    TeleportedOut,
}

impl TeleportState {
    /// Whether the source chat still accepts new prompts or mutations.
    pub fn accepts_input(self) -> bool {
        self == Self::Active
    }

    /// Transition `Active -> Freezing` before exporting the bundle.
    pub fn begin_freeze(self) -> Result<Self, TeleportError> {
        match self {
            Self::Active => Ok(Self::Freezing),
            other => Err(TeleportError::InvalidStateTransition {
                from: other,
                to: Self::Freezing,
            }),
        }
    }

    /// Transition `Freezing -> TeleportedOut` once the target commits import.
    pub fn complete_teleport(self) -> Result<Self, TeleportError> {
        match self {
            Self::Freezing => Ok(Self::TeleportedOut),
            other => Err(TeleportError::InvalidStateTransition {
                from: other,
                to: Self::TeleportedOut,
            }),
        }
    }

    /// Transition `Freezing -> Active` when a transfer aborts before target
    /// commit. Once `TeleportedOut`, a source chat can never unfreeze.
    pub fn abort_freeze(self) -> Result<Self, TeleportError> {
        match self {
            Self::Freezing => Ok(Self::Active),
            other => Err(TeleportError::InvalidStateTransition {
                from: other,
                to: Self::Active,
            }),
        }
    }
}

/// Target environment facts gathered before importing a [`TeleportBundle`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetEnvironment {
    pub installed_harnesses: Vec<String>,
    pub base_commit_present: bool,
    pub target_head_sha: Option<String>,
    pub target_working_tree_dirty: bool,
}

/// How the target machine can safely apply the bundle's git state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "strategy", rename_all = "snake_case")]
pub enum ApplyStrategy {
    /// Target is clean at `git_base_sha`; patch and untracked files apply in place.
    InPlace,
    /// Target has dirty files or a different `HEAD`; apply onto a fresh branch
    /// anchored at `git_base_sha` (in an isolated linked worktree when dirty).
    FreshBranch {
        suggested_branch: String,
        isolate_worktree: bool,
        reason: String,
    },
}

/// Result of running target preflight checks on a [`TeleportBundle`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeleportPreflight {
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply_strategy: Option<ApplyStrategy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<String>,
}

/// Build a safe default teleport branch name for `chat_id`.
pub fn default_teleport_branch(chat_id: &SessionId) -> String {
    let full = chat_id.to_string();
    let short: String = full.chars().take(8).collect();
    format!("teleport/{short}")
}

/// Run target-side preflight validation for `bundle` against `env`.
pub fn check_preflight(bundle: &TeleportBundle, env: &TargetEnvironment) -> TeleportPreflight {
    let mut blockers = Vec::new();
    if let Err(err) = bundle.verify_integrity() {
        blockers.push(err.to_string());
    }
    if !env
        .installed_harnesses
        .iter()
        .any(|id| id == &bundle.harness_id)
    {
        blockers.push(format!(
            "App '{}' is not installed on the target machine",
            bundle.harness_id
        ));
    }
    if !env.base_commit_present {
        blockers.push(format!(
            "target repository does not contain base commit {} - fetch first",
            bundle.git_base_sha
        ));
    }
    if !blockers.is_empty() {
        return TeleportPreflight {
            ready: false,
            apply_strategy: None,
            blockers,
        };
    }

    let head_matches = env
        .target_head_sha
        .as_deref()
        .is_some_and(|sha| sha.eq_ignore_ascii_case(&bundle.git_base_sha));

    let strategy = if env.target_working_tree_dirty {
        ApplyStrategy::FreshBranch {
            suggested_branch: default_teleport_branch(&bundle.chat_id),
            isolate_worktree: true,
            reason: "target working tree has uncommitted changes; apply on a fresh branch in an isolated worktree".into(),
        }
    } else if !head_matches {
        ApplyStrategy::FreshBranch {
            suggested_branch: default_teleport_branch(&bundle.chat_id),
            isolate_worktree: false,
            reason: "target HEAD differs from bundle base commit; check out a fresh branch at base commit".into(),
        }
    } else {
        ApplyStrategy::InPlace
    };

    TeleportPreflight {
        ready: true,
        apply_strategy: Some(strategy),
        blockers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn sample_bundle() -> TeleportBundle {
        let mut bundle = TeleportBundle {
            version: BUNDLE_VERSION,
            chat_id: SessionId::new(),
            harness_id: "claude".into(),
            model: Some("sonnet".into()),
            effort: Some("high".into()),
            permission_mode: Some("default".into()),
            git_base_sha: BASE_SHA.into(),
            git_branch: Some("main".into()),
            git_patch_gz: Some(gzip_compress(b"diff --git a/a b/a\n").unwrap()),
            untracked_tar_gz: Some(
                pack_tar_gz_from_entries(
                    &[("notes/todo.txt".into(), b"hello\n".to_vec())],
                    &ArchiveLimits::default(),
                )
                .unwrap(),
            ),
            native_session_archive_gz: None,
            bundle_sha256: String::new(),
        };
        bundle.seal().unwrap();
        bundle
    }

    fn build_raw_tar_gz(mut append: impl FnMut(&mut tar::Builder<GzEncoder<Vec<u8>>>)) -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = tar::Builder::new(encoder);
        append(&mut builder);
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn bundle_seal_and_verify_detect_any_field_tampering() {
        let mut bundle = sample_bundle();
        assert!(bundle.verify_integrity().is_ok());

        // Tampering with metadata fails integrity.
        bundle.model = Some("opus".into());
        assert!(matches!(
            bundle.verify_integrity(),
            Err(TeleportError::IntegrityMismatch { .. })
        ));

        // Re-sealing succeeds; tampering with payload fails.
        bundle.seal().unwrap();
        assert!(bundle.verify_integrity().is_ok());
        bundle.git_patch_gz = Some(gzip_compress(b"tampered").unwrap());
        assert!(matches!(
            bundle.verify_integrity(),
            Err(TeleportError::IntegrityMismatch { .. })
        ));

        // Unsupported version is rejected.
        bundle.version = BUNDLE_VERSION + 1;
        assert!(matches!(
            bundle.verify_integrity(),
            Err(TeleportError::UnsupportedVersion(_))
        ));
    }

    #[test]
    fn archive_validation_rejects_traversal_git_links_devices_and_bombs() {
        for bad in [
            "",
            "/etc/passwd",
            "\\windows\\system32",
            "../escape.txt",
            "a/../b.txt",
            "./dot.txt",
            "a\\b.txt",
            ".git/config",
            "sub/.GIT/hooks/post-checkout",
            "null\0byte.txt",
        ] {
            assert!(
                validate_archive_path(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }

        // Symlink inside tar is rejected.
        let symlink_tar = build_raw_tar_gz(|builder| {
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            builder
                .append_link(&mut header, "evil-link", "/etc/passwd")
                .unwrap();
        });
        assert!(matches!(
            inspect_tar_gz_entries(&symlink_tar, &ArchiveLimits::default()),
            Err(TeleportError::UnsupportedEntryType { .. })
        ));

        // Hardlink inside tar is rejected.
        let hardlink_tar = build_raw_tar_gz(|builder| {
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(tar::EntryType::Link);
            header.set_size(0);
            header.set_mode(0o644);
            builder
                .append_link(&mut header, "hard-link", "target.txt")
                .unwrap();
        });
        assert!(matches!(
            inspect_tar_gz_entries(&hardlink_tar, &ArchiveLimits::default()),
            Err(TeleportError::UnsupportedEntryType { .. })
        ));

        // Device node inside tar is rejected.
        let device_tar = build_raw_tar_gz(|builder| {
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(tar::EntryType::Char);
            header.set_size(0);
            header.set_mode(0o600);
            header.set_device_major(1).unwrap();
            header.set_device_minor(3).unwrap();
            builder
                .append_data(&mut header, "devnull", std::io::empty())
                .unwrap();
        });
        assert!(matches!(
            inspect_tar_gz_entries(&device_tar, &ArchiveLimits::default()),
            Err(TeleportError::UnsupportedEntryType { .. })
        ));

        // Raw tar header with `.git/config` is rejected.
        let git_tar = build_raw_tar_gz(|builder| {
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(3);
            header.set_mode(0o644);
            builder
                .append_data(&mut header, ".git/config", b"bad".as_slice())
                .unwrap();
        });
        assert!(matches!(
            inspect_tar_gz_entries(&git_tar, &ArchiveLimits::default()),
            Err(TeleportError::UnsafeArchivePath(_))
        ));

        // Hand-crafted tar headers carrying `../escape.txt` or `/abs/file` are rejected.
        for evil_path in [b"../escape.txt".as_slice(), b"/etc/passwd".as_slice()] {
            let mut raw_header = [0u8; 512];
            raw_header[..evil_path.len()].copy_from_slice(evil_path);
            raw_header[100..107].copy_from_slice(b"0000644");
            raw_header[108..115].copy_from_slice(b"0000000");
            raw_header[116..123].copy_from_slice(b"0000000");
            raw_header[124..135].copy_from_slice(b"00000000000");
            raw_header[136..147].copy_from_slice(b"00000000000");
            raw_header[148..156].copy_from_slice(b"        ");
            raw_header[156] = b'0';
            raw_header[257..263].copy_from_slice(b"ustar\0");
            raw_header[263..265].copy_from_slice(b"00");
            let checksum: u32 = raw_header.iter().map(|&b| u32::from(b)).sum();
            let cksum_str = format!("{checksum:06o}\0 ");
            raw_header[148..156].copy_from_slice(cksum_str.as_bytes());
            let mut stream = Vec::with_capacity(1536);
            stream.extend_from_slice(&raw_header);
            stream.extend_from_slice(&[0u8; 1024]);
            let evil_gz = gzip_compress(&stream).unwrap();
            assert!(matches!(
                inspect_tar_gz_entries(&evil_gz, &ArchiveLimits::default()),
                Err(TeleportError::UnsafeArchivePath(_))
            ));
        }

        // Gzip bomb / size cap is rejected.
        let big = vec![b'A'; 4096];
        let gz_big = gzip_compress(&big).unwrap();
        assert!(matches!(
            gzip_decompress_bounded(&gz_big, 1024),
            Err(TeleportError::ArchiveTooLarge { limit: 1024 })
        ));

        let tight = ArchiveLimits {
            max_uncompressed_bytes: 512,
            max_file_bytes: 512,
            max_entries: 10,
        };
        let tar_big = pack_tar_gz_from_entries(
            &[("big.txt".into(), vec![b'x'; 2048])],
            &ArchiveLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            inspect_tar_gz_entries(&tar_big, &tight),
            Err(TeleportError::ArchiveTooLarge { .. } | TeleportError::EntryTooLarge { .. })
        ));
    }

    #[test]
    fn tar_gz_round_trips_and_unpacks_cleanly() {
        let dir = std::env::temp_dir().join(format!("or-tp-{}", uuid::Uuid::new_v4()));
        let src = dir.join("src");
        let dst = dir.join("dst");
        std::fs::create_dir_all(src.join("nested")).unwrap();
        std::fs::write(src.join("a.txt"), b"alpha").unwrap();
        std::fs::write(src.join("nested/b.txt"), b"beta").unwrap();

        let limits = ArchiveLimits::default();
        let archive = pack_tar_gz(
            &src,
            &[PathBuf::from("a.txt"), PathBuf::from("nested/b.txt")],
            &limits,
        )
        .unwrap();
        let written = unpack_tar_gz_safe(&archive, &dst, &limits).unwrap();
        assert_eq!(written.len(), 2);
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(dst.join("nested/b.txt")).unwrap(), b"beta");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn teleport_state_machine_prevents_source_divergence() {
        let s = TeleportState::Active;
        assert!(s.accepts_input());
        assert!(s.complete_teleport().is_err());

        let frozen = s.begin_freeze().unwrap();
        assert!(!frozen.accepts_input());
        assert!(frozen.begin_freeze().is_err());

        // Abort before commit returns to Active.
        assert_eq!(frozen.abort_freeze().unwrap(), TeleportState::Active);

        // Once TeleportedOut, source can never accept input or transition back.
        let done = TeleportState::Active
            .begin_freeze()
            .unwrap()
            .complete_teleport()
            .unwrap();
        assert!(!done.accepts_input());
        assert!(done.abort_freeze().is_err());
        assert!(done.begin_freeze().is_err());
    }

    #[test]
    fn preflight_checks_app_base_commit_and_dirty_target_branch_safety() {
        let bundle = sample_bundle();

        // Clean matching target -> InPlace.
        let clean = check_preflight(
            &bundle,
            &TargetEnvironment {
                installed_harnesses: vec!["claude".into()],
                base_commit_present: true,
                target_head_sha: Some(BASE_SHA.into()),
                target_working_tree_dirty: false,
            },
        );
        assert!(clean.ready);
        assert_eq!(clean.apply_strategy, Some(ApplyStrategy::InPlace));

        // Dirty target -> FreshBranch with isolate_worktree = true.
        let dirty = check_preflight(
            &bundle,
            &TargetEnvironment {
                installed_harnesses: vec!["claude".into()],
                base_commit_present: true,
                target_head_sha: Some(BASE_SHA.into()),
                target_working_tree_dirty: true,
            },
        );
        assert!(dirty.ready);
        assert!(matches!(
            dirty.apply_strategy,
            Some(ApplyStrategy::FreshBranch {
                isolate_worktree: true,
                ..
            })
        ));

        // Missing App and missing base commit -> blocked with "App" terminology.
        let blocked = check_preflight(
            &bundle,
            &TargetEnvironment {
                installed_harnesses: vec!["codex".into()],
                base_commit_present: false,
                target_head_sha: None,
                target_working_tree_dirty: false,
            },
        );
        assert!(!blocked.ready);
        assert_eq!(blocked.blockers.len(), 2);
        assert!(blocked.blockers[0].contains("App 'claude'"));
        assert!(!blocked.blockers[0].contains("harness"));
    }

    #[test]
    fn validate_archive_path_blocks_windows_reserved_trailing_and_colons() {
        for bad in [
            "CON",
            "nul.txt",
            "sub/COM1",
            "dir/lpt9.log",
            "foo.",
            "foo ",
            "nested/bar./x",
            "stream:ads",
            "C:relative",
        ] {
            assert!(
                validate_archive_path(bad).is_err(),
                "expected UnsafeArchivePath for {bad:?}"
            );
        }
        assert!(validate_archive_path("src/console.rs").is_ok());
        assert!(validate_archive_path("docs/readme.md").is_ok());
    }

    #[test]
    fn inspect_tar_gz_rejects_case_insensitive_duplicate_files() {
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            for (name, content) in [("Readme.md", b"one".as_slice()), ("readme.md", b"two")] {
                let mut header = tar::Header::new_gnu();
                header.set_size(content.len() as u64);
                header.set_mode(0o644);
                header.set_entry_type(tar::EntryType::Regular);
                header.set_cksum();
                builder.append_data(&mut header, name, content).unwrap();
            }
            builder.finish().unwrap();
        }
        let gz = gzip_compress(&tar_buf).unwrap();
        let err = inspect_tar_gz_entries(&gz, &ArchiveLimits::default()).unwrap_err();
        assert!(matches!(err, TeleportError::UnsafeArchivePath(_)));
    }
}
