//! Git-backed per-turn shadow snapshots, safe working-tree revert, and local
//! chat forking.
//!
//! Snapshots capture a git tree object using a private temporary
//! `GIT_INDEX_FILE` outside the repository so the user's real `.git/index`,
//! staged entries, working tree, `HEAD`, and `git log` are never modified.
//! Tree objects are pinned under `refs/openremote/snapshots/<chat>/<turn>` so
//! `git gc` retains them until [`prune_old_snapshots`] removes stale refs.
//!
//! HTTP routes exposed by [`routes`] operate on this computer's working tree
//! and are peer-accessible only through the explicit `PEER_ROUTES` allowlist
//! (`Tier::Chat`, documented in `docs/cloud-trust-model.md`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::{Receipt, ReceiptStatus, Session, SessionId};
use openremote_machine::git::Links;
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;
use tokio::io::AsyncWriteExt;

use crate::app::App;
use crate::supervisor::SupervisorError;

/// Prefix under which all shadow tree snapshot refs are stored.
pub const REF_PREFIX: &str = "refs/openremote/snapshots/";

/// Default retention window used when pruning stale snapshot refs.
pub const DEFAULT_MAX_AGE_DAYS: u64 = 30;

/// Upper bound on a snapshot something waits for (a chat being stopped).
pub const CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);

/// Upper bound on a snapshot nothing waits for. The first read of a large
/// project hashes every file in it and can take minutes; it has to reach its
/// end once for the kept index to make the later ones quick.
pub const BACKGROUND_CAPTURE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How long a temporary index left by a daemon that was killed stays.
const LEFTOVER_INDEX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

const TEMP_INDEX_PREFIX: &str = "openremote-snap-";

const MAX_REF_COMPONENT_LEN: usize = 128;

#[derive(Debug, Error)]
pub enum SnapshotError {
    #[error("invalid snapshot ref {label}: {reason}")]
    InvalidRef { label: &'static str, reason: String },
    #[error("invalid git object sha: {0}")]
    InvalidSha(String),
    #[error("snapshot tree object {0} is missing from repository")]
    MissingTree(String),
    #[error("refusing unsafe repository path: {0}")]
    UnsafePath(String),
    #[error(
        "turning this back would delete or replace {0} for good, since no snapshot holds a copy - move what you want to keep somewhere else, then try again"
    )]
    WouldLose(String),
    #[error(
        "turning this back would delete or overwrite {0} in another folder, through a link that may be older than this turn - move what is new or changed there somewhere else, leave the link as it is, then try again"
    )]
    ThroughLink(String),
    #[error(
        "turning this back would empty or change a folder that {0} links to - put that folder back in the link's place, then try again"
    )]
    LinkedAway(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command failed: {0}")]
    Git(String),
}

/// Result of capturing a working tree into a pinned git tree ref.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedSnapshot {
    pub repo_root: PathBuf,
    pub tree_sha: String,
    pub ref_name: String,
}

/// Structured conflict returned when the working tree diverged from the
/// recorded post-turn snapshot and `force` was not set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreConflict {
    pub expected_tree_sha: String,
    pub current_tree_sha: String,
    pub modified_paths: Vec<String>,
}

/// Details of a completed working-tree restore.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReport {
    pub pre_turn_tree_sha: String,
    pub restored_paths: Vec<String>,
    pub removed_paths: Vec<String>,
    /// New since the snapshot, and not deleted: the ignore rules now back in
    /// place cover them.
    pub left_paths: Vec<String>,
    pub already_clean: bool,
}

/// Outcome of [`restore_snapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
    Restored(RestoreReport),
    Conflict(RestoreConflict),
}

/// Summary of a [`prune_old_snapshots`] pass.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneReport {
    pub pruned_refs: Vec<String>,
    pub kept: usize,
}

/// Whether reverting a turn touches only files or also rewinds the local chat
/// transcript back before that turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RevertMode {
    FilesOnly,
    FilesAndRewind,
}

/// Outcome of [`crate::supervisor::Supervisor::revert_turn`].
#[derive(Debug)]
pub enum RevertOutcome {
    Conflict(RestoreConflict),
    Reverted {
        report: RestoreReport,
        session: Box<Session>,
        rewound: bool,
        removed_events: usize,
    },
    SnapshotError(SnapshotError),
}

/// RAII holder for a private temporary `GIT_INDEX_FILE` outside the repo.
///
/// The `index` path itself is deliberately not created ahead of time: git
/// rejects a zero-byte file as a corrupt index, whereas a nonexistent path
/// initializes cleanly on `git read-tree`.
struct TempIndex {
    dir: PathBuf,
    path: PathBuf,
}

impl TempIndex {
    fn new() -> Result<Self, SnapshotError> {
        let dir = std::env::temp_dir().join(format!("{TEMP_INDEX_PREFIX}{}", uuid::Uuid::new_v4()));
        openremote_core::fsx::create_private_dir(&dir)?;
        let path = dir.join("index");
        Ok(Self { dir, path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Where the shadow index of `repo_root` is kept between snapshots, under
/// `dir` (the daemon's own data folder, never the repository). Git keeps each
/// file's size and times in an index, so a kept one lets the next snapshot
/// read only what changed. Callers hold the repository's snapshot lock.
pub fn kept_index(dir: &Path, repo_root: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let name = crate::receipts::hash_payload(canonical.to_string_lossy().as_bytes());
    dir.join(name).join("index")
}

/// Remove kept indexes no snapshot has used for `max_age`, and temporary ones
/// a killed daemon left in `temp`.
pub fn prune_indexes(kept: &Path, temp: &Path, max_age: Duration) {
    let now = SystemTime::now();
    let old = |path: &Path, age: Duration| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|since| since > age))
    };
    for entry in std::fs::read_dir(kept).into_iter().flatten().flatten() {
        let dir = entry.path();
        let index = dir.join("index");
        if old(if index.exists() { &index } else { &dir }, max_age) {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix(TEMP_INDEX_PREFIX))
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
        if ours && old(&entry.path(), LEFTOVER_INDEX_AGE) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Validate a single segment used inside `refs/openremote/snapshots/<chat>/<turn>`.
///
/// Rejects path traversal, path separators, `.lock` suffixes, leading/trailing
/// dots or hyphens, and every character outside ASCII `[A-Za-z0-9._-]`.
pub fn sanitize_ref_component(raw: &str, label: &'static str) -> Result<String, SnapshotError> {
    let invalid = |reason: &str| SnapshotError::InvalidRef {
        label,
        reason: reason.to_string(),
    };
    if raw.is_empty() {
        return Err(invalid("must not be empty"));
    }
    if raw.len() > MAX_REF_COMPONENT_LEN {
        return Err(invalid("exceeds 128 bytes"));
    }
    if raw.starts_with('.') || raw.ends_with('.') {
        return Err(invalid("must not start or end with '.'"));
    }
    if raw.starts_with('-') || raw.ends_with('-') {
        return Err(invalid("must not start or end with '-'"));
    }
    if raw.contains("..") {
        return Err(invalid("must not contain '..'"));
    }
    if raw.contains("@{") {
        return Err(invalid("must not contain '@{'"));
    }
    if raw.to_ascii_lowercase().ends_with(".lock") {
        return Err(invalid("must not end with '.lock'"));
    }
    if raw.contains('/') || raw.contains('\\') {
        return Err(invalid("must not contain path separators"));
    }
    if !raw
        .bytes()
        .all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-'))
    {
        return Err(invalid(
            "may contain only ASCII letters, digits, '.', '_', and '-'",
        ));
    }
    Ok(raw.to_string())
}

/// Build the full validated snapshot ref name for `(chat_id, turn_id)`.
pub fn snapshot_ref(chat_id: &str, turn_id: &str) -> Result<String, SnapshotError> {
    let chat = sanitize_ref_component(chat_id, "chat_id")?;
    let turn = sanitize_ref_component(turn_id, "turn_id")?;
    Ok(format!("{REF_PREFIX}{chat}/{turn}"))
}

/// Whether `sha` looks like a full git SHA-1 (40 hex chars) or SHA-256 (64 hex chars).
pub fn is_valid_sha(sha: &str) -> bool {
    (sha.len() == 40 || sha.len() == 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_sha(sha: &str) -> Result<&str, SnapshotError> {
    if is_valid_sha(sha) {
        Ok(sha)
    } else {
        Err(SnapshotError::InvalidSha(sha.to_string()))
    }
}

/// Validate a repository-relative path returned by git before touching disk.
fn validate_relative_repo_path(rel: &str) -> Result<PathBuf, SnapshotError> {
    if rel.is_empty() || rel.contains('\0') || rel.starts_with('/') || rel.starts_with('\\') {
        return Err(SnapshotError::UnsafePath(rel.to_string()));
    }
    let mut clean = PathBuf::new();
    for segment in rel.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.contains('\\')
            || segment.eq_ignore_ascii_case(".git")
        {
            return Err(SnapshotError::UnsafePath(rel.to_string()));
        }
        let mut components = Path::new(segment).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(part)), None) => clean.push(part),
            _ => return Err(SnapshotError::UnsafePath(rel.to_string())),
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(SnapshotError::UnsafePath(rel.to_string()));
    }
    Ok(clean)
}

fn git_command<A: AsRef<OsStr>>(
    dir: &Path,
    index_file: Option<&Path>,
    args: &[A],
) -> tokio::process::Command {
    let mut all = [
        "-c",
        "core.untrackedCache=false",
        "-c",
        "core.autocrlf=false",
        "-c",
        "core.safecrlf=false",
    ]
    .map(OsStr::new)
    .to_vec();
    all.extend(args.iter().map(|arg| -> &OsStr { arg.as_ref() }));
    let cmd = openremote_machine::git::command("git", dir, &all);
    let mut cmd = tokio::process::Command::from(cmd);
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A snapshot given up on must not go on reading the project.
        .kill_on_drop(true);
    if let Some(index) = index_file {
        cmd.env("GIT_INDEX_FILE", index);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(openremote_harness::creation_flags());
    }
    cmd
}

async fn run_git(
    dir: &Path,
    index_file: Option<&Path>,
    args: &[&str],
) -> Result<std::process::Output, SnapshotError> {
    let output = git_command(dir, index_file, args).output().await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            format!("git {} exited with {}", args.join(" "), output.status)
        } else {
            stderr
        };
        return Err(SnapshotError::Git(detail));
    }
    Ok(output)
}

fn normalize_git_path(raw: &str) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(raw.replace('/', "\\"))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(raw)
    }
}

/// Resolve the top-level working tree directory for `dir`, or `Ok(None)` when
/// `dir` is not inside a git working tree (or when `git` is not installed).
pub async fn resolve_repo_root(dir: &Path) -> Result<Option<PathBuf>, SnapshotError> {
    let Some(root) = crate::git_place::root(dir).filter(|_| dir.is_dir()) else {
        return Ok(None);
    };
    let inside = match git_command(&root, None, &["rev-parse", "--is-inside-work-tree"])
        .output()
        .await
    {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(SnapshotError::Io(err)),
    };
    if !inside.status.success() || String::from_utf8_lossy(&inside.stdout).trim() != "true" {
        return Ok(None);
    }
    let top = git_command(&root, None, &["rev-parse", "--show-toplevel"])
        .output()
        .await?;
    if !top.status.success() {
        return Ok(None);
    }
    let raw = String::from_utf8_lossy(&top.stdout).trim().to_string();
    if raw.is_empty() {
        return Ok(None);
    }
    let top = normalize_git_path(&raw);
    // A repository's settings can put its files in another folder.
    if std::fs::canonicalize(&top)? != std::fs::canonicalize(&root)? {
        return Ok(None);
    }
    Ok(Some(top))
}

async fn has_head_tree(repo_root: &Path) -> Result<bool, SnapshotError> {
    let args = ["rev-parse", "--verify", "-q", "HEAD^{tree}"];
    let out = git_command(repo_root, None, &args).output().await?;
    Ok(out.status.success())
}

/// Write a git tree object representing the current non-ignored working tree
/// (plus any files already tracked in `HEAD`, even if matched by `.gitignore`)
/// using a shadow index: the one at `kept`, left there for the next snapshot,
/// or a temporary one. Does not create or update any git ref.
pub async fn capture_working_tree(
    repo_root: &Path,
    kept: Option<&Path>,
) -> Result<String, SnapshotError> {
    let Some(index) = kept else {
        let temp = TempIndex::new()?;
        return capture_working_tree_with_index(repo_root, temp.path()).await;
    };
    if let Some(dir) = index.parent() {
        openremote_core::fsx::create_private_dir(dir)?;
    }
    clear_stale_lock(index).await;
    if index.exists() {
        match capture_into_kept_index(repo_root, index).await {
            Ok(sha) => return Ok(sha),
            // Damaged, or its objects are gone: start over from HEAD.
            Err(_) => {
                clear_stale_lock(index).await;
                std::fs::remove_file(index)?;
            }
        }
    }
    let captured = capture_working_tree_with_index(repo_root, index).await;
    if captured.is_err() {
        let _ = std::fs::remove_file(index);
    }
    captured
}

/// A git that was killed leaves its lock file, which would refuse every later
/// snapshot. The caller holds the repository's snapshot lock, so no other git
/// is using this index. Windows can hold the file a moment longer.
async fn clear_stale_lock(index: &Path) {
    let mut lock = index.as_os_str().to_owned();
    lock.push(".lock");
    for _ in 0..40 {
        match std::fs::remove_file(&lock) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            _ => return,
        }
    }
}

/// `git add -A`, but a repository inside this one is only recorded, never
/// looked into.
async fn add_all(repo_root: &Path, index_path: &Path) -> Result<(), SnapshotError> {
    let index = Some(index_path);
    let listed = run_git(repo_root, index, Links::LIST).await?;
    let links = Links::read(repo_root, &String::from_utf8_lossy(&listed.stdout));
    for call in links.map_err(SnapshotError::Git)?.add(&["-A"]) {
        let call: Vec<&str> = call.iter().map(String::as_str).collect();
        run_git(repo_root, index, &call).await?;
    }
    Ok(())
}

async fn capture_working_tree_with_index(
    repo_root: &Path,
    index_path: &Path,
) -> Result<String, SnapshotError> {
    // Seeding the shadow index from HEAD preserves force-added tracked files
    // that also match `.gitignore` without ever reading `.git/index`. On an
    // unborn branch, `--empty` initializes a valid index so `write-tree` works
    // even when the repository has zero files.
    if has_head_tree(repo_root).await? {
        run_git(repo_root, Some(index_path), &["read-tree", "HEAD"]).await?;
    } else {
        run_git(repo_root, Some(index_path), &["read-tree", "--empty"]).await?;
    }
    add_all(repo_root, index_path).await?;
    write_tree(repo_root, index_path).await
}

/// The same tree from the index the last snapshot left, reading only the
/// files that changed since.
async fn capture_into_kept_index(
    repo_root: &Path,
    index_path: &Path,
) -> Result<String, SnapshotError> {
    let index = Some(index_path);
    add_all(repo_root, index_path).await?;
    // `add` leaves two things as the last snapshot had them: a file ignored
    // since then stays in, and an ignored file HEAD has gained since then
    // stays out. Seeding from HEAD, as a new index is, would settle both.
    let ignored = async {
        run_git(
            repo_root,
            index,
            &["ls-files", "-z", "-c", "-i", "--exclude-standard"],
        )
        .await
    };
    let against_head = async {
        if !has_head_tree(repo_root).await? {
            return Ok(None);
        }
        run_git(
            repo_root,
            index,
            &[
                "diff-index",
                "--cached",
                "--no-renames",
                "--name-status",
                "--diff-filter=AD",
                "-z",
                "HEAD",
            ],
        )
        .await
        .map(Some)
    };
    let (ignored, against_head) = tokio::try_join!(ignored, against_head)?;
    let mut drop_paths: BTreeSet<&[u8]> = nul_separated(&ignored.stdout).collect();
    let mut add_paths = BTreeSet::new();
    if let Some(out) = &against_head {
        let mut added = BTreeSet::new();
        let mut fields = nul_separated(&out.stdout);
        while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
            if status == b"A" {
                added.insert(path);
            } else if std::str::from_utf8(path).is_ok_and(|rel| {
                std::fs::symlink_metadata(repo_root.join(rel)).is_ok_and(|meta| {
                    let kind = meta.file_type();
                    kind.is_file() || kind.is_symlink()
                })
            }) {
                add_paths.insert(path);
            }
        }
        drop_paths.retain(|path| added.contains(path));
    }
    update_index(repo_root, index_path, "--force-remove", &drop_paths).await?;
    update_index(repo_root, index_path, "--add", &add_paths).await?;
    write_tree(repo_root, index_path).await
}

fn nul_separated(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    raw.split(|&b| b == 0).filter(|part| !part.is_empty())
}

async fn update_index(
    repo_root: &Path,
    index_path: &Path,
    how: &str,
    paths: &BTreeSet<&[u8]>,
) -> Result<(), SnapshotError> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut payload = Vec::new();
    for path in paths {
        payload.extend_from_slice(path);
        payload.push(0);
    }
    run_git_with_input(
        repo_root,
        index_path,
        &["update-index", how, "-z", "--stdin"],
        &payload,
    )
    .await
}

async fn run_git_with_input(
    repo_root: &Path,
    index_path: &Path,
    args: &[&str],
    input: &[u8],
) -> Result<(), SnapshotError> {
    let output = feed_git(repo_root, index_path, args, input).await?;
    if !output.status.success() {
        return Err(failed(args, &output));
    }
    Ok(())
}

/// What git answered to `input`. It is read while the rest is still written,
/// or a long answer would stop both.
async fn feed_git(
    dir: &Path,
    index_path: &Path,
    args: &[&str],
    input: &[u8],
) -> Result<std::process::Output, SnapshotError> {
    let mut child = git_command(dir, Some(index_path), args)
        .stdin(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    let write = async {
        if let Some(mut stdin) = stdin {
            stdin.write_all(input).await?;
            stdin.shutdown().await?;
        }
        Ok::<(), std::io::Error>(())
    };
    let (wrote, output) = tokio::join!(write, child.wait_with_output());
    let output = output?;
    // A git that gave up says why better than the pipe it closed.
    if output.status.success() {
        wrote?;
    }
    Ok(output)
}

fn failed(args: &[&str], output: &std::process::Output) -> SnapshotError {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    SnapshotError::Git(if stderr.is_empty() {
        format!("git {} exited with {}", args.join(" "), output.status)
    } else {
        stderr
    })
}

async fn write_tree(repo_root: &Path, index_path: &Path) -> Result<String, SnapshotError> {
    let out = run_git(repo_root, Some(index_path), &["write-tree"]).await?;
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    validate_sha(&sha)?;
    Ok(sha)
}

/// Capture the working tree containing `cwd` and pin it under
/// `refs/openremote/snapshots/<chat_id>/<turn_id>`.
///
/// Returns `Ok(None)` when `cwd` is outside any git repository.
pub async fn capture_snapshot(
    cwd: &Path,
    chat_id: &str,
    turn_id: &str,
) -> Result<Option<CapturedSnapshot>, SnapshotError> {
    // Validate the ref before invoking git so callers see invalid ref errors
    // consistently even outside a repository.
    let _ = snapshot_ref(chat_id, turn_id)?;
    let Some(repo_root) = resolve_repo_root(cwd).await? else {
        return Ok(None);
    };
    capture_snapshot_in_repo(&repo_root, None, chat_id, turn_id)
        .await
        .map(Some)
}

/// Capture the working tree at a known `repo_root` and pin it under
/// `refs/openremote/snapshots/<chat_id>/<turn_id>`.
pub async fn capture_snapshot_in_repo(
    repo_root: &Path,
    kept: Option<&Path>,
    chat_id: &str,
    turn_id: &str,
) -> Result<CapturedSnapshot, SnapshotError> {
    let _ = snapshot_ref(chat_id, turn_id)?;
    let tree_sha = capture_working_tree(repo_root, kept).await?;
    pin_snapshot(repo_root, tree_sha, chat_id, turn_id).await
}

/// Keep a captured tree from `git gc` under
/// `refs/openremote/snapshots/<chat_id>/<turn_id>`.
pub async fn pin_snapshot(
    repo_root: &Path,
    tree_sha: String,
    chat_id: &str,
    turn_id: &str,
) -> Result<CapturedSnapshot, SnapshotError> {
    let ref_name = snapshot_ref(chat_id, turn_id)?;
    run_git(repo_root, None, &["update-ref", &ref_name, &tree_sha]).await?;
    Ok(CapturedSnapshot {
        repo_root: repo_root.to_path_buf(),
        tree_sha,
        ref_name,
    })
}

async fn ensure_tree_exists(repo_root: &Path, sha: &str) -> Result<(), SnapshotError> {
    validate_sha(sha)?;
    let out = git_command(repo_root, None, &["cat-file", "-t", sha])
        .output()
        .await?;
    if !out.status.success() || String::from_utf8_lossy(&out.stdout).trim() != "tree" {
        return Err(SnapshotError::MissingTree(sha.to_string()));
    }
    Ok(())
}

async fn diff_tree_paths(
    repo_root: &Path,
    from_sha: &str,
    to_sha: &str,
) -> Result<Vec<String>, SnapshotError> {
    validate_sha(from_sha)?;
    validate_sha(to_sha)?;
    let out = run_git(
        repo_root,
        None,
        &[
            "diff-tree",
            "-r",
            "--no-renames",
            "--no-commit-id",
            "--name-only",
            "-z",
            from_sha,
            to_sha,
        ],
    )
    .await?;
    let mut paths: Vec<String> = Vec::new();
    for part in out.stdout.split(|&b| b == 0) {
        if part.is_empty() {
            continue;
        }
        let path = String::from_utf8(part.to_vec())
            .map_err(|_| SnapshotError::UnsafePath(String::from_utf8_lossy(part).into_owned()))?;
        paths.push(path);
    }
    paths.sort();
    Ok(paths)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffAction {
    /// The path is not in the working tree git captured.
    Add,
    Checkout,
    Delete,
    ReplaceType,
}

/// One path a restore changes.
#[derive(Debug)]
struct Change {
    action: DiffAction,
    path: String,
    rel: PathBuf,
    /// What the restored path is, as git writes it down.
    mode: String,
    sha: String,
}

/// The mode of a repository inside this one.
const GITLINK: &str = "160000";

async fn diff_tree_actions(
    repo_root: &Path,
    from_sha: &str,
    to_sha: &str,
) -> Result<Vec<Change>, SnapshotError> {
    validate_sha(from_sha)?;
    validate_sha(to_sha)?;
    let out = run_git(
        repo_root,
        None,
        &[
            "diff-tree",
            "-r",
            "--no-renames",
            "--no-commit-id",
            "--raw",
            "--no-abbrev",
            "-z",
            from_sha,
            to_sha,
        ],
    )
    .await?;
    let mut items = Vec::new();
    let mut iter = out.stdout.split(|&b| b == 0);
    // `:<mode> <mode> <sha> <sha> <status>`, then the path.
    while let Some(entry) = iter.next() {
        if entry.is_empty() {
            continue;
        }
        let entry = String::from_utf8_lossy(entry);
        let fields: Vec<&str> = entry.split(' ').collect();
        let (&[_, mode, _, sha, status], Some(path_bytes)) = (fields.as_slice(), iter.next())
        else {
            return Err(SnapshotError::Git(
                "unexpected truncated output from git diff-tree".into(),
            ));
        };
        let path = String::from_utf8(path_bytes.to_vec()).map_err(|_| {
            SnapshotError::UnsafePath(String::from_utf8_lossy(path_bytes).into_owned())
        })?;
        let rel = validate_relative_repo_path(&path)?;
        let action = match status {
            "A" => DiffAction::Add,
            "M" => DiffAction::Checkout,
            "D" => DiffAction::Delete,
            "T" => DiffAction::ReplaceType,
            other => {
                return Err(SnapshotError::Git(format!(
                    "unexpected diff-tree status '{other}' for {path}"
                )));
            }
        };
        items.push(Change {
            action,
            path,
            rel,
            mode: mode.to_string(),
            sha: sha.to_string(),
        });
    }
    Ok(items)
}

/// A file of a tree: its mode and what it holds.
type Entry = (String, String);

/// Every file of the tree `sha`, by its path.
async fn files_of(repo_root: &Path, sha: &str) -> Result<BTreeMap<String, Entry>, SnapshotError> {
    let out = run_git(
        repo_root,
        None,
        &["ls-tree", "-r", "-z", validate_sha(sha)?],
    )
    .await?;
    let mut files = BTreeMap::new();
    for line in nul_separated(&out.stdout) {
        let line = String::from_utf8_lossy(line);
        // `<mode> <type> <sha>`, a tab, then the path.
        let Some((of, path)) = line.split_once('\t') else {
            continue;
        };
        let mut of = of.split(' ');
        if let (Some(mode), Some(_), Some(sha)) = (of.next(), of.next(), of.next()) {
            files.insert(path.to_string(), (mode.to_string(), sha.to_string()));
        }
    }
    Ok(files)
}

/// Those of `paths` that the ignore rules of the tree with these `files`
/// cover, along with this computer's own. A turn that edits or deletes a
/// `.gitignore` makes files new that were there all along, unrecorded.
async fn covered_by_rules(
    repo_root: &Path,
    tree_sha: &str,
    files: &BTreeMap<String, Entry>,
    paths: &[&str],
) -> Result<HashSet<String>, SnapshotError> {
    if paths.is_empty() {
        return Ok(HashSet::new());
    }
    // The rules alone in a folder of their own: git reads them from disk.
    let temp = TempIndex::new()?;
    let rules = temp.dir.join("rules");
    openremote_core::fsx::create_private_dir(&rules)?;
    let mut wanted = Vec::new();
    for (path, (mode, _)) in files {
        let name = path.rsplit('/').next().unwrap_or(path);
        if mode.starts_with("100") && folded(name) == ".gitignore" {
            wanted.extend_from_slice(path.as_bytes());
            wanted.push(0);
        }
    }
    run_git(repo_root, Some(temp.path()), &["read-tree", tree_sha]).await?;
    let found = run_git(repo_root, None, &["rev-parse", "--absolute-git-dir"]).await?;
    let found = String::from_utf8_lossy(&found.stdout);
    let git_dir = format!("--git-dir={}", found.trim_end_matches(['\r', '\n']));
    let work_tree = format!("--work-tree={}", rules.display());
    let there = [git_dir.as_str(), work_tree.as_str()];
    let write = [&there[..], &["checkout-index", "-f", "--stdin", "-z"]].concat();
    run_git_with_input(&rules, temp.path(), &write, &wanted).await?;

    let mut asked = Vec::new();
    for path in paths {
        // Or a name that starts with a colon would be read as a pattern.
        asked.extend_from_slice(b"./");
        asked.extend_from_slice(path.as_bytes());
        asked.push(0);
    }
    let check = [&there[..], &["check-ignore", "--no-index", "--stdin", "-z"]].concat();
    let out = feed_git(&rules, temp.path(), &check, &asked).await?;
    // 1: none of them is ignored.
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(failed(&check, &out));
    }
    let covered = nul_separated(&out.stdout).map(String::from_utf8_lossy);
    Ok(covered
        .map(|path| path.strip_prefix("./").unwrap_or(&path).to_string())
        .collect())
}

/// Whether `abs` is a junction, which git on Windows takes for a folder. A
/// symbolic link is one entry to git, everywhere.
#[cfg(windows)]
#[allow(unsafe_code)]
fn is_junction(abs: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_TAG_INFO, FileAttributeTagInfo, GetFileInformationByHandleEx,
    };
    /// FILE_FLAG_BACKUP_SEMANTICS and FILE_FLAG_OPEN_REPARSE_POINT: open a
    /// folder, and the link itself.
    const THE_LINK: u32 = 0x0200_0000 | 0x0020_0000;
    const MOUNT_POINT: u32 = 0xA000_0003;
    if !abs.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
        return false;
    }
    let mut options = std::fs::OpenOptions::new();
    let Ok(link) = options.access_mode(0).custom_flags(THE_LINK).open(abs) else {
        return false;
    };
    let mut info = FILE_ATTRIBUTE_TAG_INFO {
        FileAttributes: 0,
        ReparseTag: 0,
    };
    // SAFETY: the handle is the open link's own, and `info` is a buffer of
    // exactly the size passed for the class asked for.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            link.as_raw_handle() as _,
            FileAttributeTagInfo,
            (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    ok != 0 && info.ReparseTag == MOUNT_POINT
}

#[cfg(not(windows))]
fn is_junction(_: &Path) -> bool {
    false
}

/// When the snapshot `sha` was kept: the last time, if more than once.
async fn kept_at(repo_root: &Path, sha: &str) -> Option<SystemTime> {
    let list = [
        "for-each-ref",
        "--format=%(objectname) %(refname)",
        REF_PREFIX,
    ];
    let out = run_git(repo_root, None, &list).await.ok()?;
    let common_dir = resolve_git_common_dir(repo_root).await.ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .filter(|(object, _)| *object == sha)
        .filter_map(|(_, name)| ref_timestamp(&common_dir, name))
        .max()
}

/// Where `path` of the repository really is, as far as it exists.
fn real_place(repo_root: &Path, path: &str) -> PathBuf {
    let abs = repo_root.join(path);
    // The last part is what the path names, link or not.
    match (abs.parent(), abs.file_name()) {
        (Some(parent), Some(name)) => real_folder(parent).join(name),
        _ => abs,
    }
}

/// `dir` with its links followed, as far as it exists.
fn real_folder(dir: &Path) -> PathBuf {
    for up in dir.ancestors() {
        if let (Ok(real), Ok(rest)) = (std::fs::canonicalize(up), dir.strip_prefix(up)) {
            // Joining nothing would add a slash.
            return match rest.as_os_str().is_empty() {
                true => real,
                false => real.join(rest),
            };
        }
    }
    dir.to_path_buf()
}

/// The folder the junction `abs` leads to, there or not.
fn end_of(abs: &Path) -> PathBuf {
    std::fs::canonicalize(abs)
        .or_else(|_| std::fs::read_link(abs).map(|to| real_folder(&to)))
        .unwrap_or_else(|_| abs.to_path_buf())
}

/// The files in `folder`, by the rest of their path: the path and what it holds.
fn inside<'a>(
    files: &'a BTreeMap<String, Entry>,
    folder: &str,
) -> BTreeMap<String, (&'a str, &'a str)> {
    let start = format!("{}/", folded(folder));
    let within = files.iter().filter_map(|(path, (_, sha))| {
        let rest = folded(path).strip_prefix(&start)?.to_string();
        Some((rest, (path.as_str(), sha.as_str())))
    });
    within.collect()
}

/// Whether the snapshot with these `files` was taken with the junction `link`
/// in place, whatever its times say: it has the same files at both ends. What
/// an ignore rule names at one end is only at the other. A folder that was
/// moved away has no such copy.
async fn was_a_junction(
    repo_root: &Path,
    tree_sha: &str,
    files: &BTreeMap<String, Entry>,
    link: &str,
) -> Result<bool, SnapshotError> {
    let end = end_of(&repo_root.join(link));
    let real_root = std::fs::canonicalize(repo_root)?;
    let Ok(end) = end.strip_prefix(&real_root).map(slashed) else {
        return Ok(false);
    };
    let (here, there) = (inside(files, link), inside(files, &end));
    let mut shared = false;
    let mut alone = Vec::new();
    for (rest, (_, sha)) in &here {
        match there.get(rest) {
            Some((_, other)) if other == sha => shared = true,
            Some(_) => return Ok(false),
            None => alone.push(format!("{end}/{rest}")),
        }
    }
    if !shared {
        return Ok(false);
    }
    let only_there = there.keys().filter(|rest| !here.contains_key(*rest));
    alone.extend(only_there.map(|rest| format!("{link}/{rest}")));
    let asked: Vec<&str> = alone.iter().map(String::as_str).collect();
    let covered = covered_by_rules(repo_root, tree_sha, files, &asked).await?;
    Ok(covered.len() == asked.len())
}

/// Whether `path` is one of `links`, or behind one.
fn behind<'a>(links: &'a [String], path: &str) -> Option<&'a String> {
    links.iter().find(|link| {
        path.strip_prefix(link.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// What a restore does, settled before anything changes.
struct Plan {
    changes: Vec<Change>,
    /// Junctions made since the snapshot. The link alone goes, first.
    links: Vec<String>,
    /// Junctions that stay.
    older: Vec<String>,
    left: BTreeSet<String>,
}

async fn plan(
    repo_root: &Path,
    current_sha: &str,
    target_sha: &str,
) -> Result<Plan, SnapshotError> {
    let mut changes = diff_tree_actions(repo_root, current_sha, target_sha).await?;
    let files = files_of(repo_root, target_sha).await?;
    let new: Vec<&str> = changes
        .iter()
        .filter(|change| change.action == DiffAction::Delete)
        .map(|change| change.path.as_str())
        .collect();
    let left = covered_by_rules(repo_root, target_sha, &files, &new).await?;
    changes.retain(|change| change.action != DiffAction::Delete || !left.contains(&change.path));
    let mut plan = Plan {
        changes,
        links: Vec::new(),
        older: Vec::new(),
        left: left.into_iter().collect(),
    };
    if cfg!(windows) {
        settle_junctions(repo_root, current_sha, target_sha, &files, &mut plan).await?;
    }
    Ok(plan)
}

/// Git lists the files behind a junction as the project's own, so a restore
/// could delete them where they really are.
///
/// One made since the snapshot goes, as a link, and what the snapshot has in
/// its place is written back. An older one stays. Behind it only a file the
/// restore deletes in the project anyway may go, and nothing may change that
/// the snapshot has at the other end.
async fn settle_junctions(
    repo_root: &Path,
    current_sha: &str,
    target_sha: &str,
    files: &BTreeMap<String, Entry>,
    plan: &mut Plan,
) -> Result<(), SnapshotError> {
    let current = files_of(repo_root, current_sha).await?;
    // A folder comes before what is in it.
    let mut places = BTreeSet::new();
    let changed = plan.changes.iter().map(|change| change.path.as_str());
    for path in current.keys().map(String::as_str).chain(changed) {
        let ends = path.match_indices('/').map(|(at, _)| at);
        places.extend(ends.map(move |at| &path[..at]));
    }
    places.extend(plan.changes.iter().map(|change| change.path.as_str()));
    let real_root = std::fs::canonicalize(repo_root)?;
    let since = kept_at(repo_root, target_sha).await;
    let (mut made, mut older) = (Vec::<String>::new(), Vec::<String>::new());
    for place in places {
        let abs = repo_root.join(place);
        if behind(&made, place).is_some() || !is_junction(&abs) {
            continue;
        }
        let times = abs.symlink_metadata().map(|meta| {
            let times = [meta.created().ok(), meta.modified().ok()];
            times.into_iter().flatten().max()
        });
        // In a folder outside the project, a link is not the project's.
        let ours = real_place(repo_root, place).starts_with(&real_root);
        let newer = match (since, times.ok().flatten()) {
            (Some(since), Some(time)) => time > since,
            _ => false,
        };
        if ours && newer && !was_a_junction(repo_root, target_sha, files, place).await? {
            made.push(place.to_string());
        } else {
            older.push(place.to_string());
        }
    }

    let (made, unneeded): (Vec<String>, Vec<String>) = made.into_iter().partition(|link| {
        let one = std::slice::from_ref(link);
        files.keys().any(|path| behind(one, path).is_some())
            || plan
                .changes
                .iter()
                .any(|change| behind(one, &change.path).is_some())
    });
    older.extend(unneeded);
    plan.changes
        .retain(|change| behind(&made, &change.path).is_none());
    plan.left.retain(|path| behind(&made, path).is_none());
    for (path, (mode, sha)) in files {
        if behind(&made, path).is_some() {
            plan.changes.push(Change {
                action: DiffAction::Add,
                path: path.clone(),
                rel: validate_relative_repo_path(path)?,
                mode: mode.clone(),
                sha: sha.clone(),
            });
        }
    }
    plan.links = made;
    if older.is_empty() {
        return Ok(());
    }

    let in_project = |path: &str| {
        let real = real_place(repo_root, path);
        real.strip_prefix(&real_root).ok().map(slashed)
    };
    let removed = deleted(&plan.changes);
    let recorded: BTreeMap<String, &Entry> = files
        .iter()
        .map(|(path, entry)| (folded(path), entry))
        .collect();
    let mut emptied = BTreeSet::new();
    for (path, entry) in files {
        let Some(link) = behind(&older, path) else {
            continue;
        };
        let Some(real) = in_project(path).map(|real| folded(&real)) else {
            continue;
        };
        // The mode is no difference: a commit has one that Windows can't, and
        // git goes by it at one end only.
        let other = recorded.get(&real).is_some_and(|there| there.1 != entry.1);
        if other || removed.contains(&real) {
            emptied.insert(link.clone());
        }
    }
    if !emptied.is_empty() {
        let links: Vec<String> = emptied.into_iter().collect();
        return Err(SnapshotError::LinkedAway(links.join(" and ")));
    }

    let covered: HashSet<String> = plan.left.iter().map(|path| folded(path)).collect();
    let mut through = BTreeSet::new();
    let mut also_left = BTreeSet::new();
    for change in &plan.changes {
        if change.action == DiffAction::Add || behind(&older, &change.path).is_none() {
            continue;
        }
        let real = in_project(&change.path).map(|real| folded(&real));
        let deletes = change.action == DiffAction::Delete;
        match real {
            Some(real) if !deletes || removed.contains(&real) => {}
            Some(real) if covered.contains(&real) => {
                also_left.insert(change.path.clone());
            }
            _ => {
                through.insert(change.path.clone());
            }
        }
    }
    if !through.is_empty() {
        return Err(SnapshotError::ThroughLink(gathered(&through)));
    }
    plan.changes
        .retain(|change| !also_left.contains(&change.path));
    plan.left.extend(also_left);
    // Its own rule covers the link, not the file that goes at the other end.
    plan.left.retain(|path| {
        behind(&older, path).is_none()
            || !in_project(path).is_some_and(|real| removed.contains(&folded(&real)))
    });
    plan.older = older;
    Ok(())
}

/// The paths `changes` delete, as [`folded`] has them.
fn deleted(changes: &[Change]) -> HashSet<String> {
    let deletes = changes
        .iter()
        .filter(|change| change.action == DiffAction::Delete);
    deletes.map(|change| folded(&change.path)).collect()
}

/// `paths` in few words: the one there is, or how many and in which folder.
fn gathered(paths: &BTreeSet<String>) -> String {
    let (Some(first), Some(last)) = (paths.first(), paths.last()) else {
        return String::new();
    };
    if paths.len() == 1 {
        return first.clone();
    }
    // Sorted, so what the first and the last share, all of them do.
    let parts = first.split('/').zip(last.split('/'));
    let shared: Vec<&str> = parts.take_while(|(a, b)| a == b).map(|(a, _)| a).collect();
    if shared.is_empty() {
        format!("{} files, {first} among them,", paths.len())
    } else {
        format!("{} files in {}", paths.len(), shared.join("/"))
    }
}

/// Ends a restore that would delete or overwrite what no snapshot holds: git
/// clears whatever is in the way of a path it writes back, with all that is in
/// it. Only what the restore removes itself, and has recorded, may go.
async fn refuse_to_lose(repo_root: &Path, plan: &Plan) -> Result<(), SnapshotError> {
    let mut removed = deleted(&plan.changes);
    removed.extend(plan.links.iter().map(|link| folded(link)));
    let mut lost = BTreeSet::new();
    let mut through = BTreeSet::new();
    // Files git left out of the snapshot, where one is to be written.
    let mut unrecorded = Vec::new();
    // Folders on the way that are ones, or are not there.
    let mut clear = HashSet::new();
    'changes: for change in &plan.changes {
        let deletes = change.action == DiffAction::Delete;
        if deletes || change.action == DiffAction::Add {
            let ups: Vec<&Path> = change.rel.ancestors().skip(1).collect();
            // From the top: what is behind a link says nothing of the project.
            for up in ups.into_iter().rev() {
                if up.as_os_str().is_empty() || clear.contains(up) {
                    continue;
                }
                let abs = repo_root.join(up);
                let kind = abs.symlink_metadata().map(|meta| meta.file_type());
                let Some(kind) = kind.ok().filter(|kind| !kind.is_dir()) else {
                    clear.insert(up);
                    continue;
                };
                let up = slashed(up);
                // It goes first, and then nothing is in the way below it.
                if removed.contains(&folded(&up)) {
                    continue 'changes;
                }
                // An older one, which the plan has looked behind.
                if is_junction(&abs) {
                    continue;
                }
                if !deletes {
                    lost.insert(up);
                    continue 'changes;
                }
                if kind.is_symlink() {
                    through.insert(change.path.clone());
                    continue 'changes;
                }
            }
        }
        if deletes {
            continue;
        }
        let abs = repo_root.join(&change.rel);
        let Ok(meta) = abs.symlink_metadata() else {
            continue;
        };
        if meta.is_dir() {
            // Git leaves the folder of a repository inside as it is.
            if change.mode != GITLINK {
                unaccounted(&abs, &change.path, &removed, &mut lost);
            }
        } else if change.action == DiffAction::Add && !removed.contains(&folded(&change.path)) {
            if change.mode == GITLINK {
                lost.insert(change.path.clone());
            } else {
                unrecorded.push(change);
            }
        }
    }
    lost.extend(different(repo_root, &unrecorded).await?);
    if !lost.is_empty() {
        return Err(SnapshotError::WouldLose(gathered(&lost)));
    }
    if !through.is_empty() {
        return Err(SnapshotError::ThroughLink(gathered(&through)));
    }
    Ok(())
}

/// `path` for comparing with another, where the disk ignores case.
fn folded(path: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

/// `rel` as git writes it.
fn slashed(rel: &Path) -> String {
    let parts = rel.iter().map(|part| part.to_string_lossy());
    parts.collect::<Vec<_>>().join("/")
}

/// Adds to `lost` what the folder `abs`, which is `path` in the repository,
/// holds besides the files `removed` from it: a file, a link, or a repository.
fn unaccounted(abs: &Path, path: &str, removed: &HashSet<String>, lost: &mut BTreeSet<String>) {
    let mut ahead = vec![(abs.to_path_buf(), path.to_string())];
    while let Some((dir, path)) = ahead.pop() {
        if dir.join(".git").symlink_metadata().is_ok() {
            lost.insert(format!("{path}/.git"));
            continue;
        }
        // One that can't be read may hold anything.
        let Ok(entries) = std::fs::read_dir(&dir) else {
            lost.insert(path);
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                lost.insert(path.clone());
                continue;
            };
            let name = entry.file_name();
            let inside = format!("{path}/{}", name.to_string_lossy());
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_dir {
                ahead.push((entry.path(), inside));
            } else if name.to_str().is_none() || !removed.contains(&folded(&inside)) {
                lost.insert(inside);
            }
        }
    }
}

/// Those of `changes` whose file on disk is not already the one to be written,
/// as git compares them.
async fn different(repo_root: &Path, changes: &[&Change]) -> Result<Vec<String>, SnapshotError> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let temp = TempIndex::new()?;
    let mut entries = Vec::new();
    for change in changes {
        let entry = format!("{} {}\t{}\0", change.mode, change.sha, change.path);
        entries.extend_from_slice(entry.as_bytes());
    }
    let list = ["update-index", "-z", "--index-info"];
    run_git_with_input(repo_root, temp.path(), &list, &entries).await?;
    // It fails when a file differs, which the next call says better.
    let refresh = ["update-index", "-q", "--refresh"];
    git_command(repo_root, Some(temp.path()), &refresh)
        .output()
        .await?;
    let differ = ["diff-files", "--name-only", "-z"];
    let out = run_git(repo_root, Some(temp.path()), &differ).await?;
    let paths = nul_separated(&out.stdout).map(String::from_utf8_lossy);
    Ok(paths.map(std::borrow::Cow::into_owned).collect())
}

fn remove_working_entry(abs: &Path) -> Result<bool, SnapshotError> {
    let meta = match std::fs::symlink_metadata(abs) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(SnapshotError::Io(err)),
    };
    let is_symlink = meta.file_type().is_symlink();
    if meta.is_dir() && !is_symlink {
        // Leave real directories (such as embedded repositories or submodules)
        // intact rather than recursively deleting unowned trees.
        return Ok(false);
    }
    match std::fs::remove_file(abs) {
        Ok(()) => Ok(true),
        #[cfg(windows)]
        Err(err) if is_symlink && err.kind() == std::io::ErrorKind::PermissionDenied => {
            std::fs::remove_dir(abs)?;
            Ok(true)
        }
        Err(err) => Err(SnapshotError::Io(err)),
    }
}

/// Remove empty directories left behind by removed files, stopping strictly
/// below `repo_root` and leaving directories holding ignored files intact. A
/// link stays, and so does a folder in `targets`, which a link leads to.
fn prune_empty_parents(repo_root: &Path, dirs: BTreeSet<PathBuf>, targets: &HashSet<PathBuf>) {
    // Deepest paths first so nested empty directories collapse in one pass.
    let mut ordered: Vec<PathBuf> = dirs.into_iter().collect();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.components().count()));
    for start in ordered {
        let mut cursor = start.as_path();
        while cursor != repo_root && cursor.starts_with(repo_root) {
            // Windows removes a junction as if it were an empty folder.
            let link = cursor
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_symlink());
            let target = !targets.is_empty()
                && std::fs::canonicalize(cursor).is_ok_and(|real| targets.contains(&real));
            if link || target || std::fs::remove_dir(cursor).is_err() {
                break;
            }
            let Some(parent) = cursor.parent() else {
                break;
            };
            cursor = parent;
        }
    }
}

async fn checkout_paths_from_tree(
    repo_root: &Path,
    tree_sha: &str,
    paths: &[String],
) -> Result<(), SnapshotError> {
    if paths.is_empty() {
        return Ok(());
    }
    let temp = TempIndex::new()?;
    run_git(repo_root, Some(temp.path()), &["read-tree", tree_sha]).await?;
    let mut payload = Vec::new();
    for path in paths {
        payload.extend_from_slice(path.as_bytes());
        payload.push(0);
    }
    run_git_with_input(
        repo_root,
        temp.path(),
        &["checkout-index", "-f", "--stdin", "-z"],
        &payload,
    )
    .await
}

/// Restore `repo_root`'s working tree to `pre_turn_tree_sha`.
///
/// When `post_turn_tree_sha` is provided and `force` is `false`, checks whether
/// the current non-ignored working tree still matches `post_turn_tree_sha`. If
/// files were modified since the turn completed, returns
/// [`RestoreOutcome::Conflict`] with the modified paths without changing disk.
///
/// Untracked non-ignored files added since `pre_turn_tree_sha` are deleted and
/// empty parent directories are pruned; `.gitignore`d files and the user's real
/// `.git/index` are left untouched. When writing a path back would delete
/// something no snapshot holds, nothing is changed, whatever `force` says
/// ([`SnapshotError::WouldLose`]). A new file that the restored ignore rules
/// cover is left where it is. `kept` is the index to read the working
/// tree with, as in [`capture_working_tree`].
pub async fn restore_snapshot(
    repo_root: &Path,
    kept: Option<&Path>,
    pre_turn_tree_sha: &str,
    post_turn_tree_sha: Option<&str>,
    force: bool,
) -> Result<RestoreOutcome, SnapshotError> {
    ensure_tree_exists(repo_root, pre_turn_tree_sha).await?;
    if let Some(post_sha) = post_turn_tree_sha {
        validate_sha(post_sha)?;
    }

    let current_tree_sha = capture_working_tree(repo_root, kept).await?;
    if !force {
        if let Some(post_sha) = post_turn_tree_sha {
            if current_tree_sha != post_sha {
                ensure_tree_exists(repo_root, post_sha).await?;
                let modified_paths =
                    diff_tree_paths(repo_root, post_sha, &current_tree_sha).await?;
                return Ok(RestoreOutcome::Conflict(RestoreConflict {
                    expected_tree_sha: post_sha.to_string(),
                    current_tree_sha,
                    modified_paths,
                }));
            }
        }
    }

    if current_tree_sha == pre_turn_tree_sha {
        return Ok(RestoreOutcome::Restored(RestoreReport {
            pre_turn_tree_sha: pre_turn_tree_sha.to_string(),
            restored_paths: Vec::new(),
            removed_paths: Vec::new(),
            left_paths: Vec::new(),
            already_clean: true,
        }));
    }

    // Parse and validate every path before removing or overwriting anything.
    let plan = plan(repo_root, &current_tree_sha, pre_turn_tree_sha).await?;
    refuse_to_lose(repo_root, &plan).await?;
    // One that leads out of the project may lead where nothing can be made.
    for link in &plan.older {
        let end = end_of(&repo_root.join(link));
        let one = std::slice::from_ref(link);
        let writes = |change: &Change| {
            change.action != DiffAction::Delete && behind(one, &change.path).is_some()
        };
        if !end.starts_with(real_folder(repo_root)) && plan.changes.iter().any(writes) {
            std::fs::create_dir_all(end)?;
        }
    }
    let mut removed_paths = Vec::new();
    let mut to_checkout = Vec::new();
    let mut dirty_parents = BTreeSet::new();
    for link in plan.links {
        let abs = repo_root.join(&link);
        if is_junction(&abs) && remove_working_entry(&abs)? {
            dirty_parents.extend(abs.parent().map(Path::to_path_buf));
            removed_paths.push(link);
        }
    }

    for Change {
        action, path, rel, ..
    } in plan.changes
    {
        match action {
            DiffAction::Delete => {
                let abs = repo_root.join(&rel);
                if remove_working_entry(&abs)? {
                    if let Some(parent) = abs.parent() {
                        dirty_parents.insert(parent.to_path_buf());
                    }
                    removed_paths.push(path);
                }
            }
            DiffAction::ReplaceType => {
                let abs = repo_root.join(&rel);
                let _ = remove_working_entry(&abs)?;
                if let Some(parent) = abs.parent() {
                    dirty_parents.insert(parent.to_path_buf());
                }
                to_checkout.push(path);
            }
            DiffAction::Add | DiffAction::Checkout => {
                to_checkout.push(path);
            }
        }
    }

    // Collapse empty directories before checkout so a path that switched from
    // directory back to regular file has no empty directory blocking it.
    let ends = plan.older.iter().map(|link| end_of(&repo_root.join(link)));
    prune_empty_parents(repo_root, dirty_parents, &ends.collect());
    // Git can't write through a junction whose folder the turn deleted.
    to_checkout.sort_by_key(|path| behind(&plan.older, path).is_some());
    for link in &plan.older {
        let one = std::slice::from_ref(link);
        if to_checkout.iter().any(|path| behind(one, path).is_some()) {
            std::fs::create_dir_all(end_of(&repo_root.join(link)))?;
        }
    }
    checkout_paths_from_tree(repo_root, pre_turn_tree_sha, &to_checkout).await?;

    to_checkout.sort();
    removed_paths.sort();
    Ok(RestoreOutcome::Restored(RestoreReport {
        pre_turn_tree_sha: pre_turn_tree_sha.to_string(),
        restored_paths: to_checkout,
        removed_paths,
        left_paths: plan.left.into_iter().collect(),
        already_clean: false,
    }))
}

async fn resolve_git_common_dir(repo_root: &Path) -> Result<PathBuf, SnapshotError> {
    let out = run_git(repo_root, None, &["rev-parse", "--git-common-dir"]).await?;
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let path = normalize_git_path(&raw);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(repo_root.join(path))
    }
}

fn ref_timestamp(common_dir: &Path, ref_name: &str) -> Option<SystemTime> {
    let mut loose = common_dir.to_path_buf();
    for segment in ref_name.split('/') {
        loose.push(segment);
    }
    if let Ok(meta) = std::fs::metadata(&loose) {
        if let Ok(modified) = meta.modified() {
            return Some(modified);
        }
    }
    let mut reflog = common_dir.join("logs");
    for segment in ref_name.split('/') {
        reflog.push(segment);
    }
    if let Ok(raw) = std::fs::read_to_string(&reflog) {
        if let Some(secs) = raw.lines().rev().find_map(parse_reflog_unix_secs) {
            return Some(UNIX_EPOCH + Duration::from_secs(secs));
        }
    }
    if let Ok(meta) = std::fs::metadata(&reflog) {
        if let Ok(modified) = meta.modified() {
            return Some(modified);
        }
    }
    std::fs::metadata(common_dir.join("packed-refs"))
        .ok()
        .and_then(|meta| meta.modified().ok())
}

fn parse_reflog_unix_secs(line: &str) -> Option<u64> {
    let header = line.split('\t').next()?;
    let mut parts = header.rsplit(' ');
    let _tz = parts.next()?;
    parts.next()?.parse::<u64>().ok()
}

fn prune_empty_snapshot_dirs(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            prune_empty_snapshot_dirs(&path);
            let _ = std::fs::remove_dir(&path);
        }
    }
}

/// Delete `refs/openremote/snapshots/...` refs older than `max_age_days`.
pub async fn prune_old_snapshots(
    repo_root: &Path,
    max_age_days: u64,
) -> Result<PruneReport, SnapshotError> {
    prune_old_snapshots_at(repo_root, max_age_days, SystemTime::now()).await
}

async fn prune_old_snapshots_at(
    repo_root: &Path,
    max_age_days: u64,
    now: SystemTime,
) -> Result<PruneReport, SnapshotError> {
    let Some(root) = resolve_repo_root(repo_root).await? else {
        return Ok(PruneReport::default());
    };
    let common_dir = resolve_git_common_dir(&root).await?;
    let out = run_git(
        &root,
        None,
        &["for-each-ref", "--format=%(refname)", REF_PREFIX],
    )
    .await?;
    let max_age = Duration::from_secs(max_age_days.saturating_mul(86_400));
    let cutoff = now.checked_sub(max_age).unwrap_or(UNIX_EPOCH);

    let mut report = PruneReport::default();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let ref_name = line.trim();
        if ref_name.is_empty() || !ref_name.starts_with(REF_PREFIX) {
            continue;
        }
        let Some(stamp) = ref_timestamp(&common_dir, ref_name) else {
            report.kept += 1;
            continue;
        };
        if stamp <= cutoff {
            run_git(&root, None, &["update-ref", "-d", ref_name]).await?;
            report.pruned_refs.push(ref_name.to_string());
        } else {
            report.kept += 1;
        }
    }

    let snap_dir = common_dir.join("refs").join("openremote").join("snapshots");
    prune_empty_snapshot_dirs(&snap_dir);
    let _ = std::fs::remove_dir(&snap_dir);
    Ok(report)
}

// ---- Local HTTP routes (console-only, never in PEER_ROUTES) ----

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/sessions/{id}/snapshots", get(list_snapshots))
        .route("/sessions/{id}/turns/{turn_id}/revert", post(revert_turn))
        .route("/sessions/{id}/fork", post(fork_chat))
}

fn default_true() -> bool {
    true
}

fn clean_request_id(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn map_supervisor_error(err: SupervisorError) -> Response {
    let status = match &err {
        SupervisorError::NotFound(_) => StatusCode::NOT_FOUND,
        SupervisorError::Conflict(_) => StatusCode::CONFLICT,
        SupervisorError::Harness(_) => StatusCode::BAD_REQUEST,
        SupervisorError::Store(_) | SupervisorError::Driver(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_error(status, &err.to_string())
}

fn map_snapshot_error(err: SnapshotError) -> Response {
    let status = match &err {
        SnapshotError::InvalidRef { .. } | SnapshotError::InvalidSha(_) => StatusCode::BAD_REQUEST,
        SnapshotError::MissingTree(_) => StatusCode::NOT_FOUND,
        SnapshotError::WouldLose(_)
        | SnapshotError::ThroughLink(_)
        | SnapshotError::LinkedAway(_) => StatusCode::CONFLICT,
        SnapshotError::UnsafePath(_) => StatusCode::UNPROCESSABLE_ENTITY,
        SnapshotError::Io(_) | SnapshotError::Git(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_error(status, &err.to_string())
}

/// `GET /sessions/{id}/snapshots` - list recorded per-turn shadow snapshots.
async fn list_snapshots(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(session_id) = SessionId::parse(&id) else {
        return json_error(StatusCode::BAD_REQUEST, "bad session id");
    };
    match app.supervisor.turn_snapshots(&session_id) {
        Ok(snapshots) => Json(json!({
            "session_id": session_id,
            "snapshots": snapshots,
        }))
        .into_response(),
        Err(err) => map_supervisor_error(err),
    }
}

#[derive(Deserialize)]
struct RevertBody {
    #[serde(default)]
    request_id: Option<String>,
    mode: RevertMode,
    #[serde(default)]
    force: bool,
}

/// `POST /sessions/{id}/turns/{turn_id}/revert` - restore files to their
/// pre-turn snapshot and optionally rewind the local chat transcript.
async fn revert_turn(
    State(app): State<Arc<App>>,
    AxumPath((id, turn_id)): AxumPath<(String, String)>,
    Json(body): Json<RevertBody>,
) -> Response {
    let request_id = clean_request_id(body.request_id.as_deref());
    if let Some(rid) = &request_id {
        if let Some(receipt) = app.supervisor.receipt(rid) {
            return crate::http::receipt_response(&receipt);
        }
    }
    let Some(session_id) = SessionId::parse(&id) else {
        return json_error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let Ok(turn) = turn_id.parse::<u64>() else {
        return json_error(StatusCode::BAD_REQUEST, "bad turn id");
    };

    match app
        .supervisor
        .revert_turn(&session_id, turn, body.mode, body.force)
        .await
    {
        Ok(RevertOutcome::Conflict(conflict)) => {
            let payload = json!({
                "error": "working tree changed since this turn finished; pass force: true to overwrite",
                "code": "dirty_since_turn",
                "session_id": session_id,
                "turn": turn,
                "expected_tree_sha": conflict.expected_tree_sha,
                "current_tree_sha": conflict.current_tree_sha,
                "modified_paths": conflict.modified_paths,
            });
            (StatusCode::CONFLICT, Json(payload)).into_response()
        }
        Ok(RevertOutcome::Reverted {
            report,
            session,
            rewound,
            removed_events,
        }) => {
            // The chat got shorter without an event to say so: its last one
            // again makes every open stream look.
            if rewound {
                if let Some(raw) = app
                    .supervisor
                    .turn_events(&session_id)
                    .last()
                    .and_then(|event| serde_json::to_string(event).ok())
                {
                    app.supervisor.announce(raw);
                }
            }
            let payload = json!({
                "reverted": true,
                "mode": body.mode,
                "session_id": session_id,
                "turn": turn,
                "pre_turn_tree_sha": report.pre_turn_tree_sha,
                "restored_paths": report.restored_paths,
                "removed_paths": report.removed_paths,
                "left_paths": report.left_paths,
                "already_clean": report.already_clean,
                "rewound": rewound,
                "removed_events": removed_events,
                "session": session,
            });
            if let Some(rid) = request_id {
                app.supervisor.record_receipt(Receipt {
                    request_id: rid,
                    session_id: Some(session_id),
                    status: ReceiptStatus::Completed,
                    result: Some(payload.clone()),
                    error: None,
                    updated_at: openremote_core::now_ms(),
                });
            }
            (StatusCode::OK, Json(payload)).into_response()
        }
        Ok(RevertOutcome::SnapshotError(err)) => {
            if let Some(rid) = request_id {
                app.supervisor.record_receipt(Receipt {
                    request_id: rid,
                    session_id: Some(session_id),
                    status: ReceiptStatus::Failed,
                    result: None,
                    error: Some(err.to_string()),
                    updated_at: openremote_core::now_ms(),
                });
            }
            map_snapshot_error(err)
        }
        Err(err) => {
            if let Some(rid) = request_id {
                app.supervisor.record_receipt(Receipt {
                    request_id: rid,
                    session_id: Some(session_id),
                    status: ReceiptStatus::Failed,
                    result: None,
                    error: Some(err.to_string()),
                    updated_at: openremote_core::now_ms(),
                });
            }
            map_supervisor_error(err)
        }
    }
}

#[derive(Deserialize)]
struct ForkBody {
    #[serde(default)]
    request_id: Option<String>,
    before_message_id: String,
    #[serde(default = "default_true")]
    exclusive: bool,
}

/// `POST /sessions/{id}/fork` - create a new local stopped chat copying the
/// messages preceding `before_message_id` with `harness_session_ref` cleared.
async fn fork_chat(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    peer: Option<axum::Extension<crate::host::PeerOrigin>>,
    Json(body): Json<ForkBody>,
) -> Response {
    let request_id = clean_request_id(body.request_id.as_deref());
    if let Some(rid) = &request_id {
        if let Some(receipt) = app.supervisor.receipt(rid) {
            return crate::http::receipt_response(&receipt);
        }
    }
    let Some(session_id) = SessionId::parse(&id) else {
        return json_error(StatusCode::BAD_REQUEST, "bad session id");
    };
    let target = body.before_message_id.trim();
    if target.is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "before_message_id must not be empty",
        );
    }
    match app
        .supervisor
        .fork_chat_before_message(&session_id, target, body.exclusive)
    {
        Ok(mut forked) => {
            // A fork created by a remote peer must be synced so the caller
            // can open and continue it immediately. The fork of a chat that
            // is on Cloud is on Cloud too: left private, it would be missing
            // from the very list its chat is in.
            if let Some(me) = app.cloud.device_id() {
                let source_synced = app
                    .supervisor
                    .session(&session_id)
                    .is_ok_and(|source| source.executor == Some(me));
                if peer.is_some() || source_synced {
                    if let Ok(synced) = app.supervisor.sync_session(&forked.session.id, me) {
                        forked.session = synced;
                    }
                }
            }
            let payload = json!({
                "session": forked.session,
                "source_session_id": session_id,
                "before_message_id": target,
                "exclusive": body.exclusive,
                "copied_messages": forked.copied_messages,
            });
            if let Some(rid) = request_id {
                app.supervisor.record_receipt(Receipt {
                    request_id: rid,
                    session_id: Some(forked.session.id),
                    status: ReceiptStatus::Completed,
                    result: Some(payload.clone()),
                    error: None,
                    updated_at: openremote_core::now_ms(),
                });
            }
            (StatusCode::CREATED, Json(payload)).into_response()
        }
        Err(err) => {
            if let Some(rid) = request_id {
                app.supervisor.record_receipt(Receipt {
                    request_id: rid,
                    session_id: Some(session_id),
                    status: ReceiptStatus::Failed,
                    result: None,
                    error: Some(err.to_string()),
                    updated_at: openremote_core::now_ms(),
                });
            }
            map_supervisor_error(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::sync::Mutex as StdMutex;

    use axum::body::Body;
    use axum::http::Request;
    use openremote_core::model::TurnSnapshot;
    use openremote_core::{
        ChatMessage, DeviceId, EventPayload, MessageRole, SessionStatus, Store, TurnOutcome,
    };
    use serde_json::Value;
    use tower::ServiceExt;

    fn run_git_sync(dir: &Path, args: &[&str]) -> String {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(dir)
            .args(args)
            .stdin(Stdio::null())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(openremote_harness::creation_flags());
        }
        let out = cmd.output().expect("git runs");
        assert!(
            out.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn init_repo() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().expect("tempdir");
        run_git_sync(tmp.path(), &["init"]);
        run_git_sync(tmp.path(), &["config", "user.name", "Test User"]);
        run_git_sync(tmp.path(), &["config", "user.email", "test@example.com"]);
        run_git_sync(tmp.path(), &["config", "core.autocrlf", "false"]);
        fs::write(
            tmp.path().join(".gitignore"),
            "node_modules/\ntarget/\n*.log\n",
        )
        .unwrap();
        fs::write(tmp.path().join("tracked.txt"), "v1\n").unwrap();
        fs::create_dir_all(tmp.path().join("src")).unwrap();
        fs::write(
            tmp.path().join("src/lib.rs"),
            "pub fn answer() -> u32 { 42 }\n",
        )
        .unwrap();
        run_git_sync(tmp.path(), &["add", "."]);
        run_git_sync(tmp.path(), &["commit", "-m", "initial"]);
        tmp
    }

    /// A repository an agent made inside the project brings settings of its
    /// own: a snapshot records its commit and starts nothing it names.
    #[tokio::test]
    async fn a_snapshot_starts_nothing_a_repository_inside_names() {
        let repo = init_repo();
        let root = resolve_repo_root(repo.path()).await.unwrap().unwrap();
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();
        run_git_sync(&sub, &["init"]);
        fs::write(sub.join("a.txt"), "one\n").unwrap();
        run_git_sync(&sub, &["add", "."]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        run_git_sync(&sub, &[&who[..], &["commit", "-m", "one"]].concat());
        let kept = repo.path().join(".git/kept-index");
        let first = capture_working_tree(&root, Some(&kept)).await.unwrap();

        let filter = "echo ran >> ran.log; cat";
        run_git_sync(&sub, &["config", "filter.x.clean", filter]);
        fs::write(sub.join(".gitattributes"), "*.txt filter=x\n").unwrap();
        fs::write(sub.join("a.txt"), "two\n").unwrap();
        let next = capture_working_tree(&root, Some(&kept)).await.unwrap();
        assert_eq!(first, next);
        assert!(!sub.join("ran.log").exists());
        let listed = run_git_sync(&root, &["ls-tree", &next, "sub"]);
        assert!(listed.starts_with("160000 commit"), "{listed}");
    }

    #[test]
    fn ref_sanitization_rejects_traversal_and_bad_git_ref_chars() {
        assert_eq!(
            snapshot_ref("550e8400-e29b-41d4-a716-446655440000", "0-pre").unwrap(),
            "refs/openremote/snapshots/550e8400-e29b-41d4-a716-446655440000/0-pre"
        );
        assert_eq!(
            snapshot_ref("chat_1.a", "turn_2").unwrap(),
            "refs/openremote/snapshots/chat_1.a/turn_2"
        );

        let bad_values = [
            "",
            ".",
            "..",
            "../heads/main",
            "a/../b",
            "a..b",
            ".hidden",
            "trailing.",
            "-flag",
            "flag-",
            "foo.lock",
            "foo.LOCK",
            "a/b",
            "a\\b",
            "has space",
            "a~1",
            "a^2",
            "a:b",
            "a?b",
            "a*b",
            "a[0]",
            "head@{0}",
            "a\0b",
            "line\nbreak",
        ];
        for bad in bad_values {
            assert!(
                sanitize_ref_component(bad, "chat_id").is_err(),
                "expected rejection for {bad:?}"
            );
            assert!(
                snapshot_ref(bad, "0").is_err(),
                "expected snapshot_ref chat rejection for {bad:?}"
            );
            assert!(
                snapshot_ref("chat-1", bad).is_err(),
                "expected snapshot_ref turn rejection for {bad:?}"
            );
        }
        let too_long = "a".repeat(MAX_REF_COMPONENT_LEN + 1);
        assert!(sanitize_ref_component(&too_long, "chat_id").is_err());
    }

    #[test]
    fn unsafe_repo_paths_are_rejected() {
        for bad in [
            "",
            "/abs",
            "\\abs",
            "../escape",
            "a/../b",
            "./a",
            ".git",
            ".git/config",
            "sub/.GIT/hooks",
            "a\\b",
            "a\0b",
        ] {
            assert!(
                validate_relative_repo_path(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
        assert_eq!(
            validate_relative_repo_path("src/my file.rs").unwrap(),
            PathBuf::from("src").join("my file.rs")
        );
    }

    #[tokio::test]
    async fn non_git_directory_returns_none_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let captured = capture_snapshot(tmp.path(), "chat-1", "0-pre")
            .await
            .unwrap();
        assert_eq!(captured, None);

        let pruned = prune_old_snapshots(tmp.path(), DEFAULT_MAX_AGE_DAYS)
            .await
            .unwrap();
        assert!(pruned.pruned_refs.is_empty());
        assert_eq!(pruned.kept, 0);
    }

    #[tokio::test]
    async fn temp_index_is_removed_on_drop_after_success_and_error() {
        let dir_after_ok = {
            let temp = TempIndex::new().unwrap();
            let dir = temp.dir.clone();
            assert!(dir.is_dir());
            assert!(!temp.path().exists());
            fs::write(temp.path(), b"dummy").unwrap();
            dir
        };
        assert!(!dir_after_ok.exists());

        let tmp_non_repo = tempfile::tempdir().unwrap();
        let temp = TempIndex::new().unwrap();
        let dir_after_err = temp.dir.clone();
        let res = capture_working_tree_with_index(tmp_non_repo.path(), temp.path()).await;
        assert!(res.is_err());
        drop(temp);
        assert!(!dir_after_err.exists());
    }

    #[tokio::test]
    async fn capture_and_revert_handle_untracked_files_and_preserve_ignored_files() {
        let repo = init_repo();
        let root = repo.path();

        // Pre-existing ignored files and a pre-existing untracked non-ignored file.
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(
            root.join("node_modules/pkg/index.js"),
            "module.exports = 1;\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::write(root.join("target/debug/bin"), "binary").unwrap();
        fs::write(root.join("keep_untracked.txt"), "before turn\n").unwrap();

        // Force-added tracked file that matches `.gitignore`.
        fs::write(root.join("tracked.log"), "initial log\n").unwrap();
        run_git_sync(root, &["add", "-f", "tracked.log"]);
        run_git_sync(root, &["commit", "-m", "track force-added log"]);

        // Capture pre-turn snapshot from a nested subdirectory to verify root detection.
        let pre = capture_snapshot(&root.join("src"), "chat-abc", "0-pre")
            .await
            .unwrap()
            .expect("git snapshot captured");
        assert_eq!(pre.ref_name, "refs/openremote/snapshots/chat-abc/0-pre");
        assert_eq!(
            run_git_sync(root, &["rev-parse", &pre.ref_name]),
            pre.tree_sha
        );

        // Simulate an agent turn: edit tracked, edit force-added log, delete file,
        // create untracked non-ignored files (including spaces and nested dirs),
        // modify ignored files, and create new ignored files inside a new dir.
        fs::write(root.join("tracked.txt"), "agent edited\n").unwrap();
        fs::write(root.join("tracked.log"), "agent log edit\n").unwrap();
        fs::remove_file(root.join("src/lib.rs")).unwrap();
        fs::write(root.join("keep_untracked.txt"), "edited untracked\n").unwrap();
        fs::write(root.join("agent new file.txt"), "brand new\n").unwrap();
        fs::create_dir_all(root.join("generated/nested")).unwrap();
        fs::write(root.join("generated/nested/temp.rs"), "// temp\n").unwrap();
        fs::create_dir_all(root.join("mixed_dir")).unwrap();
        fs::write(root.join("mixed_dir/untracked.txt"), "remove me\n").unwrap();
        fs::write(root.join("mixed_dir/debug.log"), "keep ignored\n").unwrap();
        fs::write(
            root.join("node_modules/pkg/index.js"),
            "module.exports = 2;\n",
        )
        .unwrap();
        fs::write(root.join("build.log"), "fresh log\n").unwrap();

        let post = capture_snapshot(root, "chat-abc", "0-post")
            .await
            .unwrap()
            .expect("post snapshot captured");
        assert_ne!(pre.tree_sha, post.tree_sha);

        // Editing an ignored file after the turn must not trigger a conflict.
        fs::write(root.join("build.log"), "fresh log appended\n").unwrap();

        let outcome = restore_snapshot(root, None, &pre.tree_sha, Some(&post.tree_sha), false)
            .await
            .unwrap();
        let RestoreOutcome::Restored(report) = outcome else {
            panic!("expected clean restore, got {outcome:?}");
        };
        assert!(!report.already_clean);
        assert!(
            report
                .removed_paths
                .contains(&"agent new file.txt".to_string())
        );
        assert!(
            report
                .removed_paths
                .contains(&"generated/nested/temp.rs".to_string())
        );
        assert!(
            report
                .removed_paths
                .contains(&"mixed_dir/untracked.txt".to_string())
        );

        // Tracked, force-added, deleted, and pre-existing untracked files restored.
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "v1\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("tracked.log")).unwrap(),
            "initial log\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("src/lib.rs")).unwrap(),
            "pub fn answer() -> u32 { 42 }\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("keep_untracked.txt")).unwrap(),
            "before turn\n"
        );

        // Agent-introduced untracked files and empty directories are gone.
        assert!(!root.join("agent new file.txt").exists());
        assert!(!root.join("generated").exists());
        assert!(!root.join("mixed_dir/untracked.txt").exists());

        // Ignored files (and the directory containing one) are preserved untouched.
        assert_eq!(
            fs::read_to_string(root.join("node_modules/pkg/index.js")).unwrap(),
            "module.exports = 2;\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("target/debug/bin")).unwrap(),
            "binary"
        );
        assert_eq!(
            fs::read_to_string(root.join("build.log")).unwrap(),
            "fresh log appended\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("mixed_dir/debug.log")).unwrap(),
            "keep ignored\n"
        );

        // Re-running restore when already at pre-turn tree is a no-op.
        let again = restore_snapshot(root, None, &pre.tree_sha, None, false)
            .await
            .unwrap();
        assert!(matches!(
            again,
            RestoreOutcome::Restored(RestoreReport {
                already_clean: true,
                ..
            })
        ));
    }

    /// A kept index gives the tree a new one would, whatever changed between
    /// two snapshots, and git finds the unchanged files in it.
    #[tokio::test]
    async fn a_kept_index_captures_what_a_new_one_would() {
        let tmp = init_repo();
        let root = tmp.path();
        let data = tempfile::tempdir().unwrap();
        let index = kept_index(data.path(), root);
        let same = async |what: &str| {
            let fresh = capture_working_tree(root, None).await.unwrap();
            let kept = capture_working_tree(root, Some(&index)).await.unwrap();
            assert_eq!(kept, fresh, "{what}");
            kept
        };
        let first = same("the first snapshot").await;
        assert!(index.is_file());
        assert_eq!(same("nothing changed").await, first);

        fs::write(root.join("tracked.txt"), "changed\n").unwrap();
        fs::write(root.join("notes.txt"), "untracked\n").unwrap();
        fs::remove_file(root.join("src/lib.rs")).unwrap();
        assert_ne!(same("edited, added and deleted").await, first);

        fs::write(root.join("app.log"), "ignored\n").unwrap();
        same("an ignored file").await;
        // Ignored after a snapshot already had it.
        fs::write(
            root.join(".gitignore"),
            "node_modules/\ntarget/\n*.log\nnotes.txt\n",
        )
        .unwrap();
        same("a file ignored since").await;
        // Tracked although ignored, after a snapshot left it out.
        run_git_sync(root, &["add", "-f", "app.log"]);
        run_git_sync(root, &["commit", "-q", "-m", "keep the log"]);
        same("an ignored file HEAD has gained").await;
        fs::write(root.join("app.log"), "more\n").unwrap();
        same("that file edited").await;
        fs::remove_file(root.join("app.log")).unwrap();
        same("that file deleted").await;
        run_git_sync(root, &["reset", "-q", "--hard", "HEAD~1"]);
        same("HEAD without it again").await;
    }

    #[tokio::test]
    async fn a_kept_index_survives_a_killed_git_and_damage() {
        let tmp = init_repo();
        let root = tmp.path();
        let data = tempfile::tempdir().unwrap();
        let index = kept_index(data.path(), root);
        let first = capture_working_tree(root, Some(&index)).await.unwrap();
        fs::write(index.with_file_name("index.lock"), b"").unwrap();
        assert_eq!(
            capture_working_tree(root, Some(&index)).await.unwrap(),
            first
        );
        fs::write(&index, b"not an index").unwrap();
        assert_eq!(
            capture_working_tree(root, Some(&index)).await.unwrap(),
            first
        );
    }

    #[test]
    fn pruning_indexes_takes_only_old_ones_of_ours() {
        let kept = tempfile::tempdir().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let index = kept_index(kept.path(), Path::new("a-project"));
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        fs::write(&index, b"index").unwrap();
        let leftover = temp
            .path()
            .join(format!("{TEMP_INDEX_PREFIX}{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&leftover).unwrap();
        prune_indexes(kept.path(), temp.path(), Duration::from_secs(60));
        assert!(index.exists() && leftover.exists(), "both are new");
        std::thread::sleep(Duration::from_millis(20));
        prune_indexes(kept.path(), temp.path(), Duration::ZERO);
        assert!(!index.exists());
        assert!(leftover.exists(), "a running capture may own it");
    }

    #[tokio::test]
    async fn real_staged_index_head_and_log_are_untouched() {
        let repo = init_repo();
        let root = repo.path();

        // Stage one modified file and one new file in the user's real index,
        // then make a further unstaged edit on disk.
        fs::write(root.join("tracked.txt"), "staged version\n").unwrap();
        fs::write(root.join("staged_new.txt"), "staged brand new\n").unwrap();
        run_git_sync(root, &["add", "tracked.txt", "staged_new.txt"]);
        fs::write(root.join("tracked.txt"), "unstaged working version\n").unwrap();
        fs::write(root.join("untracked.txt"), "not staged\n").unwrap();

        let index_before = fs::read(root.join(".git/index")).unwrap();
        let cached_before = run_git_sync(root, &["diff", "--cached"]);
        let head_before = run_git_sync(root, &["rev-parse", "HEAD"]);
        let log_before = run_git_sync(root, &["log", "--oneline"]);

        let pre = capture_snapshot(root, "chat-idx", "0-pre")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
        assert_eq!(run_git_sync(root, &["diff", "--cached"]), cached_before);

        // Modify working tree and restore.
        fs::write(root.join("tracked.txt"), "agent rewrite\n").unwrap();
        fs::write(root.join("agent_only.txt"), "drop me\n").unwrap();
        let post = capture_snapshot(root, "chat-idx", "0-post")
            .await
            .unwrap()
            .unwrap();
        let outcome = restore_snapshot(root, None, &pre.tree_sha, Some(&post.tree_sha), false)
            .await
            .unwrap();
        assert!(matches!(outcome, RestoreOutcome::Restored(_)));

        // Exact `.git/index` bytes, staged diff, HEAD, and git log are unchanged.
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
        assert_eq!(run_git_sync(root, &["diff", "--cached"]), cached_before);
        assert_eq!(run_git_sync(root, &["rev-parse", "HEAD"]), head_before);
        assert_eq!(run_git_sync(root, &["log", "--oneline"]), log_before);
        // Working tree is back to the unstaged pre-turn version.
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "unstaged working version\n"
        );
        assert!(!root.join("agent_only.txt").exists());
    }

    #[tokio::test]
    async fn dirty_after_turn_refuses_without_force_and_succeeds_with_force() {
        let repo = init_repo();
        let root = repo.path();

        let pre = capture_snapshot(root, "chat-dirty", "0-pre")
            .await
            .unwrap()
            .unwrap();
        fs::write(root.join("tracked.txt"), "agent change\n").unwrap();
        let post = capture_snapshot(root, "chat-dirty", "0-post")
            .await
            .unwrap()
            .unwrap();

        // User edits a file and adds another after the turn settled.
        fs::write(root.join("tracked.txt"), "user follow-up edit\n").unwrap();
        fs::write(root.join("user_note.txt"), "important\n").unwrap();

        let conflict = restore_snapshot(root, None, &pre.tree_sha, Some(&post.tree_sha), false)
            .await
            .unwrap();
        match conflict {
            RestoreOutcome::Conflict(info) => {
                assert_eq!(info.expected_tree_sha, post.tree_sha);
                assert_ne!(info.current_tree_sha, post.tree_sha);
                assert_eq!(info.modified_paths, vec!["tracked.txt", "user_note.txt"]);
            }
            RestoreOutcome::Restored(_) => panic!("expected dirty-after-turn conflict"),
        }
        // Files must still hold the user's edits after refusal.
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "user follow-up edit\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("user_note.txt")).unwrap(),
            "important\n"
        );

        // Passing `force = true` overrides the warning and restores cleanly.
        let forced = restore_snapshot(root, None, &pre.tree_sha, Some(&post.tree_sha), true)
            .await
            .unwrap();
        assert!(matches!(forced, RestoreOutcome::Restored(_)));
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "v1\n"
        );
        assert!(!root.join("user_note.txt").exists());
    }

    #[tokio::test]
    async fn unborn_empty_repo_and_file_dir_swap_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        run_git_sync(root, &["init"]);

        // Completely empty repository with unborn HEAD and autocrlf enabled,
        // confirming snapshots preserve exact LF and CRLF bytes on restore.
        run_git_sync(root, &["config", "core.autocrlf", "true"]);
        let empty = capture_snapshot(root, "chat-unborn", "0-pre")
            .await
            .unwrap()
            .unwrap();
        fs::write(root.join("shape"), "i am a file\n").unwrap();
        fs::write(root.join("windows.txt"), "line1\r\nline2\r\n").unwrap();
        let with_file = capture_snapshot(root, "chat-unborn", "1-pre")
            .await
            .unwrap()
            .unwrap();

        // Replace regular file `shape` with a directory `shape/inner.txt` and alter CRLF file.
        fs::remove_file(root.join("shape")).unwrap();
        fs::create_dir_all(root.join("shape")).unwrap();
        fs::write(root.join("shape/inner.txt"), "inside dir\n").unwrap();
        fs::write(root.join("windows.txt"), "changed\n").unwrap();

        let back_to_file = restore_snapshot(root, None, &with_file.tree_sha, None, false)
            .await
            .unwrap();
        assert!(matches!(back_to_file, RestoreOutcome::Restored(_)));
        assert!(root.join("shape").is_file());
        assert_eq!(
            fs::read_to_string(root.join("shape")).unwrap(),
            "i am a file\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("windows.txt")).unwrap(),
            "line1\r\nline2\r\n"
        );

        // Restore all the way back to the empty tree.
        let back_to_empty = restore_snapshot(root, None, &empty.tree_sha, None, false)
            .await
            .unwrap();
        assert!(matches!(back_to_empty, RestoreOutcome::Restored(_)));
        assert!(!root.join("shape").exists());
        assert!(!root.join("windows.txt").exists());
    }

    /// A folder now stands where a file was, or a file where a folder was, and
    /// it holds what no snapshot does: nothing at all is changed.
    #[tokio::test]
    async fn turning_back_never_deletes_what_no_snapshot_holds() {
        type Turn = fn(&Path);
        fn ignore(root: &Path, line: &str) {
            fs::create_dir_all(root.join(".git/info")).unwrap();
            fs::write(root.join(".git/info/exclude"), line).unwrap();
        }
        let turns: [(&str, &str, Turn); 6] = [
            ("thing/.git", "thing/work.txt", |root| {
                let thing = root.join("thing");
                fs::remove_file(&thing).unwrap();
                fs::create_dir(&thing).unwrap();
                run_git_sync(&thing, &["init"]);
                fs::write(thing.join("work.txt"), "kept\n").unwrap();
                run_git_sync(&thing, &["add", "."]);
                let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
                run_git_sync(&thing, &[&who[..], &["commit", "-m", "one"]].concat());
            }),
            ("thing/in/a.log", "thing/in/a.log", |root| {
                fs::remove_file(root.join("thing")).unwrap();
                fs::create_dir_all(root.join("thing/in")).unwrap();
                fs::write(root.join("thing/known.txt"), "known\n").unwrap();
                fs::write(root.join("thing/in/a.log"), "kept\n").unwrap();
            }),
            ("deep", "deep", |root| {
                fs::remove_dir_all(root.join("deep")).unwrap();
                ignore(root, "deep\n");
                fs::write(root.join("deep"), "kept\n").unwrap();
            }),
            ("thing", "thing", |root| {
                ignore(root, "thing\n");
                fs::write(root.join("thing"), "kept\n").unwrap();
            }),
            // A repository made in a folder of the project.
            ("deep/in/x.txt", "deep/in/x.txt", |root| {
                let sub = root.join("deep/in");
                fs::write(sub.join("x.txt"), "kept\n").unwrap();
                run_git_sync(&sub, &["init"]);
                run_git_sync(&sub, &["add", "."]);
                let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
                run_git_sync(&sub, &[&who[..], &["commit", "-m", "one"]].concat());
            }),
            ("deep/x.txt", "deep/x.txt", |root| {
                ignore(root, "deep/x.txt\n");
                fs::write(root.join("deep/x.txt"), "kept\n").unwrap();
            }),
        ];
        for (named, kept, turn) in turns {
            let repo = init_repo();
            let root = repo.path();
            fs::write(root.join("thing"), "a file\n").unwrap();
            fs::create_dir_all(root.join("deep/in")).unwrap();
            fs::write(root.join("deep/x.txt"), "x\n").unwrap();
            fs::write(root.join("deep/in/x.txt"), "x\n").unwrap();
            let pre = capture_working_tree(root, None).await.unwrap();
            turn(root);
            fs::write(root.join("new.txt"), "new\n").unwrap();
            fs::write(root.join("tracked.txt"), "edited\n").unwrap();
            for force in [false, true] {
                let refused = restore_snapshot(root, None, &pre, None, force).await;
                match refused {
                    Err(SnapshotError::WouldLose(path)) => assert_eq!(path, named),
                    other => panic!("{named}: {other:?}"),
                }
            }
            assert_eq!(fs::read_to_string(root.join(kept)).unwrap(), "kept\n");
            assert_eq!(fs::read_to_string(root.join("new.txt")).unwrap(), "new\n");
            let tracked = fs::read_to_string(root.join("tracked.txt")).unwrap();
            assert_eq!(tracked, "edited\n");
        }
    }

    /// The same shapes, with nothing in them that a snapshot does not hold.
    #[tokio::test]
    async fn turning_back_replaces_what_the_snapshot_holds() {
        let repo = init_repo();
        let root = repo.path();
        fs::write(root.join("thing"), "a file\n").unwrap();
        fs::write(root.join("same.txt"), "same\n").unwrap();
        fs::create_dir(root.join("deep")).unwrap();
        fs::write(root.join("deep/x.txt"), "x\n").unwrap();
        let pre = capture_working_tree(root, None).await.unwrap();

        fs::remove_file(root.join("thing")).unwrap();
        fs::create_dir_all(root.join("thing/in/empty")).unwrap();
        fs::write(root.join("thing/a.txt"), "a\n").unwrap();
        fs::write(root.join("thing/in/b.txt"), "b\n").unwrap();
        fs::remove_dir_all(root.join("deep")).unwrap();
        fs::write(root.join("deep"), "a file now\n").unwrap();
        // Ignored since, but still what it was.
        fs::create_dir_all(root.join(".git/info")).unwrap();
        fs::write(root.join(".git/info/exclude"), "same.txt\n").unwrap();

        restore_snapshot(root, None, &pre, None, false)
            .await
            .unwrap();
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(read("thing"), "a file\n");
        assert_eq!(read("deep/x.txt"), "x\n");
        assert_eq!(read("same.txt"), "same\n");
        fs::write(root.join(".git/info/exclude"), "").unwrap();
        assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
    }

    fn restored(done: Result<RestoreOutcome, SnapshotError>) -> RestoreReport {
        match done {
            Ok(RestoreOutcome::Restored(report)) => report,
            other => panic!("{other:?}"),
        }
    }

    /// The refusal counts what is in the way, so nobody moves one a time.
    #[tokio::test]
    async fn turning_back_names_all_that_is_in_the_way_at_once() {
        let of = |paths: &[&str]| gathered(&paths.iter().map(ToString::to_string).collect());
        assert_eq!(of(&["a/b.txt"]), "a/b.txt");
        assert_eq!(of(&["a/b/1", "a/b/2", "a/c"]), "3 files in a");
        assert_eq!(of(&["ab/1", "ac/1"]), "2 files, ab/1 among them,");

        let repo = init_repo();
        let root = repo.path();
        fs::write(root.join("thing"), "a file\n").unwrap();
        let pre = capture_working_tree(root, None).await.unwrap();
        fs::remove_file(root.join("thing")).unwrap();
        fs::create_dir_all(root.join("thing/in")).unwrap();
        for name in ["a.log", "b.log", "in/c.log"] {
            fs::write(root.join("thing").join(name), "kept\n").unwrap();
        }
        match restore_snapshot(root, None, &pre, None, true).await {
            Err(SnapshotError::WouldLose(paths)) => assert_eq!(paths, "3 files in thing"),
            other => panic!("{other:?}"),
        }
    }

    /// Without its `.gitignore`, what was ignored all along looks new.
    #[tokio::test]
    async fn turning_back_leaves_what_the_restored_rules_ignore() {
        let repo = init_repo();
        let root = repo.path();
        fs::create_dir_all(root.join("node_modules/x")).unwrap();
        fs::create_dir_all(root.join("app")).unwrap();
        fs::write(root.join("app/.gitignore"), ".env\n").unwrap();
        let ignored = [":odd.log", "app/.env", "node_modules/x/a.js"];
        // Windows has no such name.
        let ignored = if cfg!(windows) {
            &ignored[1..]
        } else {
            &ignored[..]
        };
        for path in ignored {
            fs::write(root.join(path), "mine\n").unwrap();
        }
        let pre = capture_working_tree(root, None).await.unwrap();

        fs::remove_file(root.join(".gitignore")).unwrap();
        fs::write(root.join("app/.gitignore"), "# none\n").unwrap();
        fs::write(root.join("new.txt"), "new\n").unwrap();
        fs::write(root.join("app/new.env"), "new\n").unwrap();
        let report = restored(restore_snapshot(root, None, &pre, None, false).await);
        assert_eq!(report.left_paths, ignored);
        assert_eq!(report.removed_paths, ["app/new.env", "new.txt"]);
        for path in ignored {
            assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "mine\n");
        }
        assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
    }

    /// The link goes, so what is behind it is in nobody's way.
    #[cfg(unix)]
    #[tokio::test]
    async fn turning_back_puts_a_folder_back_where_the_turn_linked_it_away() {
        let repo = init_repo();
        let root = repo.path();
        fs::create_dir_all(root.join("deep/in")).unwrap();
        fs::write(root.join("deep/x.txt"), "x\n").unwrap();
        fs::write(root.join("deep/in/y.txt"), "y\n").unwrap();
        let pre = capture_working_tree(root, None).await.unwrap();
        fs::rename(root.join("deep"), root.join("moved")).unwrap();
        std::os::unix::fs::symlink("moved", root.join("deep")).unwrap();
        fs::write(root.join("moved/x.txt"), "edited\n").unwrap();
        restore_snapshot(root, None, &pre, None, false)
            .await
            .unwrap();
        assert!(root.join("deep").symlink_metadata().unwrap().is_dir());
        assert_eq!(fs::read_to_string(root.join("deep/x.txt")).unwrap(), "x\n");
        assert!(!root.join("moved").exists());
        assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
    }

    #[cfg(windows)]
    fn junction(link: &Path, to: &Path) {
        // cmd takes a forward slash in a path for the start of a switch.
        let plain = |path: &Path| path.components().collect::<PathBuf>();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(plain(link))
            .arg(plain(to))
            .output()
            .unwrap();
        assert!(made.status.success());
    }

    /// Git on Windows takes what is behind a junction for the project's own.
    /// One the turn made goes, and nothing behind it.
    #[cfg(windows)]
    #[tokio::test]
    async fn turning_back_removes_the_turns_junction_and_nothing_behind_it() {
        let elsewhere = tempfile::tempdir().unwrap();
        let precious = elsewhere.path().join("precious.txt");
        fs::write(&precious, "mine\n").unwrap();
        // A new name, a file's, and a folder's that had the same file.
        for name in ["linked", "thing", "deep"] {
            let repo = init_repo();
            let root = repo.path();
            fs::write(root.join("thing"), "a file\n").unwrap();
            fs::create_dir(root.join("deep")).unwrap();
            fs::write(root.join("deep/precious.txt"), "the project's\n").unwrap();
            let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
            let pre = pre.unwrap().tree_sha;
            let _ = fs::remove_file(root.join(name));
            let _ = fs::remove_dir_all(root.join(name));
            junction(&root.join(name), elsewhere.path());
            let report = restored(restore_snapshot(root, None, &pre, None, true).await);
            assert_eq!(report.removed_paths, [name]);
            assert_eq!(fs::read_to_string(&precious).unwrap(), "mine\n");
            assert!(!is_junction(&root.join(name)));
            assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
        }
    }

    /// The moved copy is the only one, and the junction shows it twice.
    #[cfg(windows)]
    #[tokio::test]
    async fn turning_back_fills_a_folder_the_turn_swapped_for_a_junction() {
        let repo = init_repo();
        let root = repo.path();
        fs::create_dir_all(root.join("real/in")).unwrap();
        fs::write(root.join("real/a.txt"), "a\n").unwrap();
        fs::write(root.join("real/in/b.txt"), "b\n").unwrap();
        fs::write(root.join("real/c.log"), "ignored\n").unwrap();
        let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
        let pre = pre.unwrap().tree_sha;
        fs::rename(root.join("real"), root.join("moved")).unwrap();
        junction(&root.join("real"), &root.join("moved"));
        fs::write(root.join("moved/a.txt"), "edited\n").unwrap();
        restore_snapshot(root, None, &pre, None, false)
            .await
            .unwrap();
        assert!(root.join("real").symlink_metadata().unwrap().is_dir());
        let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(read("real/a.txt"), "a\n");
        assert_eq!(read("real/in/b.txt"), "b\n");
        assert_eq!(read("moved/c.log"), "ignored\n");
        assert!(!root.join("moved/a.txt").exists());
        assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
    }

    /// The same swap with a junction that is older: it may not go, and
    /// emptying the folder behind it would empty what the snapshot has.
    #[cfg(windows)]
    #[tokio::test]
    async fn turning_back_empties_nothing_behind_an_older_junction() {
        let repo = init_repo();
        let root = repo.path();
        fs::create_dir(root.join("real")).unwrap();
        fs::create_dir(root.join("moved")).unwrap();
        fs::write(root.join("real/a.txt"), "a\n").unwrap();
        junction(&root.join("spare"), &root.join("moved"));
        let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
        let pre = pre.unwrap().tree_sha;
        fs::rename(root.join("real/a.txt"), root.join("moved/a.txt")).unwrap();
        fs::remove_dir(root.join("real")).unwrap();
        fs::rename(root.join("spare"), root.join("real")).unwrap();
        match restore_snapshot(root, None, &pre, None, true).await {
            Err(SnapshotError::LinkedAway(link)) => assert_eq!(link, "real"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read_to_string(root.join("moved/a.txt")).unwrap(), "a\n");
        assert!(is_junction(&root.join("real")));
    }

    /// Remade by an installer, or copied with the project: its times are
    /// newer than the snapshot, which has the same files at both ends.
    #[cfg(windows)]
    #[tokio::test]
    async fn turning_back_keeps_a_junction_that_was_remade() {
        let repo = init_repo();
        let root = repo.path();
        fs::write(root.join(".gitignore"), "/pkg/one/cache\n").unwrap();
        fs::create_dir_all(root.join("pkg/one/cache")).unwrap();
        fs::write(root.join("pkg/one/a.js"), "a\n").unwrap();
        // Ignored at one end only.
        fs::write(root.join("pkg/one/cache/c"), "c\n").unwrap();
        junction(&root.join("link"), &root.join("pkg/one"));
        let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
        let pre = pre.unwrap().tree_sha;
        fs::remove_dir(root.join("link")).unwrap();
        junction(&root.join("link"), &root.join("pkg/one"));
        fs::write(root.join("pkg/one/a.js"), "edited\n").unwrap();
        fs::write(root.join("pkg/one/new.js"), "new\n").unwrap();
        let report = restored(restore_snapshot(root, None, &pre, None, false).await);
        assert!(!report.removed_paths.contains(&"link".to_string()));
        assert!(is_junction(&root.join("link")));
        let a = fs::read_to_string(root.join("pkg/one/a.js")).unwrap();
        assert_eq!(a, "a\n");
        assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
    }

    /// Git takes a program's mode from the commit at one end of a junction,
    /// and at the other from Windows, which has none.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_program_behind_a_junction_stops_no_turning_back() {
        let repo = init_repo();
        let root = repo.path();
        fs::create_dir(root.join("tools")).unwrap();
        fs::write(root.join("tools/run.sh"), "run\n").unwrap();
        run_git_sync(root, &["add", "--chmod=+x", "tools/run.sh"]);
        run_git_sync(root, &["commit", "-m", "tool"]);
        junction(&root.join("link"), &root.join("tools"));
        let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
        let pre = pre.unwrap().tree_sha;
        let modes = run_git_sync(root, &["ls-tree", "-r", &pre]);
        assert!(modes.contains("100755") && modes.contains("link/run.sh"));
        fs::write(root.join("tracked.txt"), "edited\n").unwrap();
        restore_snapshot(root, None, &pre, None, false)
            .await
            .unwrap();
        let tracked = fs::read_to_string(root.join("tracked.txt")).unwrap();
        assert_eq!(tracked, "v1\n");
    }

    /// The link comes first by name, and leads nowhere until its folder is
    /// back.
    #[cfg(windows)]
    #[tokio::test]
    async fn turning_back_fills_a_deleted_folder_a_junction_leads_to() {
        for committed in [true, false] {
            let repo = init_repo();
            let root = repo.path();
            fs::create_dir_all(root.join("zone/in")).unwrap();
            fs::write(root.join("zone/a.txt"), "a\n").unwrap();
            fs::write(root.join("zone/in/b.txt"), "b\n").unwrap();
            if !committed {
                // Then only the link's files are recorded.
                fs::write(root.join(".gitignore"), "/zone\n").unwrap();
            }
            junction(&root.join("link"), &root.join("zone"));
            let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
            let pre = pre.unwrap().tree_sha;
            fs::remove_dir_all(root.join("zone")).unwrap();
            restore_snapshot(root, None, &pre, None, false)
                .await
                .unwrap();
            assert!(is_junction(&root.join("link")));
            let b = fs::read_to_string(root.join("zone/in/b.txt")).unwrap();
            assert_eq!(b, "b\n");
            assert_eq!(capture_working_tree(root, None).await.unwrap(), pre);
        }
    }

    /// A junction that was there before the turn stays, whatever is new or
    /// changed behind it.
    #[cfg(windows)]
    #[tokio::test]
    async fn turning_back_keeps_an_older_junction() {
        let repo = init_repo();
        let root = repo.path();
        fs::create_dir_all(root.join("skills/one")).unwrap();
        fs::write(root.join("skills/one/a.md"), "a\n").unwrap();
        fs::create_dir(root.join("skills/empty")).unwrap();
        junction(&root.join("link"), &root.join("skills/one"));
        junction(&root.join("bare"), &root.join("skills/empty"));
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("old.txt"), "old\n").unwrap();
        junction(&root.join("away"), elsewhere.path());
        let pre = capture_snapshot(root, "chat", "1-pre").await.unwrap();
        let pre = pre.unwrap().tree_sha;

        fs::write(root.join("link/new.md"), "new\n").unwrap();
        fs::write(root.join("link/a.md"), "edited\n").unwrap();
        fs::write(root.join("bare/new.md"), "new\n").unwrap();
        restore_snapshot(root, None, &pre, None, false)
            .await
            .unwrap();
        assert!(!root.join("skills/one/new.md").exists());
        let a = fs::read_to_string(root.join("skills/one/a.md")).unwrap();
        assert_eq!(a, "a\n");
        for link in ["link", "bare", "away"] {
            assert!(is_junction(&root.join(link)), "{link}");
            assert!(root.join(link).is_dir(), "{link}");
        }

        for (name, had) in [("new.txt", None), ("old.txt", Some("old\n"))] {
            let file = elsewhere.path().join(name);
            fs::write(&file, "the turn's\n").unwrap();
            match restore_snapshot(root, None, &pre, None, true).await {
                Err(SnapshotError::ThroughLink(path)) => assert_eq!(path, format!("away/{name}")),
                other => panic!("{name}: {other:?}"),
            }
            assert_eq!(fs::read_to_string(&file).unwrap(), "the turn's\n");
            // The way out the refusal names.
            fs::remove_file(&file).unwrap();
            restore_snapshot(root, None, &pre, None, true)
                .await
                .unwrap();
            assert_eq!(fs::read_to_string(&file).ok().as_deref(), had);
            assert!(is_junction(&root.join("away")));
        }
    }

    #[tokio::test]
    async fn prune_old_snapshots_removes_only_stale_refs() {
        let repo = init_repo();
        let root = repo.path();

        let old = capture_snapshot(root, "chat-old", "0-pre")
            .await
            .unwrap()
            .unwrap();
        let fresh = capture_snapshot(root, "chat-fresh", "0-pre")
            .await
            .unwrap()
            .unwrap();

        // Backdate the loose ref for `chat-old` by 45 days.
        let old_ref_path = root
            .join(".git")
            .join("refs")
            .join("openremote")
            .join("snapshots")
            .join("chat-old")
            .join("0-pre");
        let stale_time = SystemTime::now() - Duration::from_secs(45 * 86_400);
        fs::OpenOptions::new()
            .write(true)
            .open(&old_ref_path)
            .unwrap()
            .set_modified(stale_time)
            .unwrap();

        let report = prune_old_snapshots(root, DEFAULT_MAX_AGE_DAYS)
            .await
            .unwrap();
        assert_eq!(report.pruned_refs, vec![old.ref_name]);
        assert_eq!(report.kept, 1);
        assert!(!old_ref_path.exists());
        assert_eq!(
            run_git_sync(root, &["rev-parse", &fresh.ref_name]),
            fresh.tree_sha
        );

        // Pack remaining refs and prune with a future clock to verify packed ref removal.
        run_git_sync(root, &["pack-refs", "--all"]);
        let future = SystemTime::now() + Duration::from_secs(31 * 86_400);
        let packed_report = prune_old_snapshots_at(root, DEFAULT_MAX_AGE_DAYS, future)
            .await
            .unwrap();
        assert_eq!(packed_report.pruned_refs, vec![fresh.ref_name]);
        assert_eq!(packed_report.kept, 0);
        assert_eq!(run_git_sync(root, &["for-each-ref", REF_PREFIX]), "");
    }

    fn test_app(data_dir: &Path) -> Arc<App> {
        let store = Arc::new(StdMutex::new(Store::open(data_dir.to_path_buf()).unwrap()));
        let supervisor = crate::Supervisor::new(Arc::clone(&store), crate::HarnessRegistry::none());
        App::assemble(
            crate::AppOptions {
                data_dir: data_dir.to_path_buf(),
                token: "secret-token".into(),
                cloud: openremote_cloud::CloudConfig::from_env(),
            },
            store,
            supervisor,
        )
    }

    async fn send_json(
        router: axum::Router,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(tok) = token {
            builder = builder.header("authorization", format!("Bearer {tok}"));
        }
        let req = match body {
            Some(val) => builder
                .header("content-type", "application/json")
                .body(Body::from(val.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let resp = router.oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    fn seed_session(
        app: &App,
        workspace: PathBuf,
        status: SessionStatus,
        synced: bool,
    ) -> SessionId {
        let mut store = crate::supervisor::lock_recovering(&app.store);
        let executor = if synced {
            let dev = DeviceId::new();
            store.set_this_device(Some(dev)).unwrap();
            Some(dev)
        } else {
            None
        };
        let id = SessionId::new();
        let session = Session {
            id,
            harness: "claude".into(),
            app_account_id: None,
            workspace: Some(workspace),
            status,
            model: Some("sonnet".into()),
            endpoint_id: None,
            effort: None,
            permission_mode: None,
            harness_session_ref: Some("native-resume-id".into()),
            created_at: 100,
            updated_at: 100,
            last_prompt_at: None,
            last_error: None,
            next_turn: 2,
            fast: false,
            approved_tools: Vec::new(),
            executor,
            title: Some("Demo chat".into()),
            title_source: Some(openremote_core::TitleSource::User),
            queue: Vec::new(),
            queue_paused: false,
            mentioned_chats: Vec::new(),
            parent: None,
            carry_transcript: None,
            next_app: None,
            bot_id: None,
            participant_bot_ids: Vec::new(),
            brief_mode: None,
            started_by: None,
            rule_id: None,
            imported_from: None,
            pinned: false,
            limit: None,
            moved_to: None,
            moving_to: None,
        };
        store
            .append_batch(
                id,
                vec![
                    EventPayload::SessionCreated { session },
                    EventPayload::SessionStatusChanged {
                        status: SessionStatus::Working,
                        reason: None,
                    },
                    EventPayload::TurnStarted { turn: 0 },
                    EventPayload::MessageAdded {
                        message: ChatMessage {
                            id: "msg-1".into(),
                            turn: 0,
                            role: MessageRole::User,
                            text: "first".into(),
                            origin: None,
                            by: None,
                            images: Vec::new(),
                            media: Vec::new(),
                        },
                    },
                    EventPayload::MessageAdded {
                        message: ChatMessage {
                            id: "msg-2".into(),
                            turn: 0,
                            role: MessageRole::Assistant,
                            text: "first answer".into(),
                            origin: None,
                            by: None,
                            images: Vec::new(),
                            media: Vec::new(),
                        },
                    },
                    EventPayload::TurnCompleted {
                        turn: 0,
                        outcome: "success".into(),
                        coarse: TurnOutcome::Completed,
                    },
                    EventPayload::SessionStatusChanged {
                        status: SessionStatus::Working,
                        reason: None,
                    },
                    EventPayload::TurnStarted { turn: 1 },
                    EventPayload::MessageAdded {
                        message: ChatMessage {
                            id: "msg-3".into(),
                            turn: 1,
                            role: MessageRole::User,
                            text: "second".into(),
                            origin: None,
                            by: None,
                            images: Vec::new(),
                            media: Vec::new(),
                        },
                    },
                    EventPayload::TurnCompleted {
                        turn: 1,
                        outcome: "success".into(),
                        coarse: TurnOutcome::Completed,
                    },
                    EventPayload::SessionStatusChanged {
                        status,
                        reason: None,
                    },
                ],
            )
            .unwrap();
        id
    }

    #[tokio::test]
    async fn http_routes_list_revert_fork_and_stay_unreachable_from_peers() {
        let data = tempfile::tempdir().unwrap();
        let repo = init_repo();
        let root = repo.path();
        let app = test_app(data.path());
        let sid = seed_session(&app, root.to_path_buf(), SessionStatus::Stopped, false);

        // Capture turn 1 pre and post snapshots.
        let pre = capture_snapshot(root, &sid.to_string(), "1-pre")
            .await
            .unwrap()
            .unwrap();
        fs::write(root.join("tracked.txt"), "turn 1 edit\n").unwrap();
        fs::write(root.join("turn1_new.txt"), "added in turn 1\n").unwrap();
        let post = capture_snapshot(root, &sid.to_string(), "1-post")
            .await
            .unwrap()
            .unwrap();
        {
            let mut store = crate::supervisor::lock_recovering(&app.store);
            store
                .record_pre_turn_snapshot(TurnSnapshot {
                    session_id: sid,
                    turn: 1,
                    repo_root: pre.repo_root.clone(),
                    pre_turn_tree_sha: pre.tree_sha.clone(),
                    pre_turn_ref: Some(pre.ref_name.clone()),
                    post_turn_tree_sha: None,
                    post_turn_ref: None,
                    created_at: 1000,
                    completed_at: None,
                    turn_start_seq: Some(6),
                })
                .unwrap();
            store
                .record_post_turn_snapshot(
                    &sid,
                    1,
                    post.tree_sha.clone(),
                    Some(post.ref_name),
                    1100,
                )
                .unwrap();
        }

        let router = crate::http::router(Arc::clone(&app));

        // Unauthenticated requests are refused.
        let (status, _) = send_json(
            router.clone(),
            "GET",
            &format!("/sessions/{sid}/snapshots"),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        // GET snapshots returns the recorded entry.
        let (status, body) = send_json(
            router.clone(),
            "GET",
            &format!("/sessions/{sid}/snapshots"),
            Some("secret-token"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["snapshots"].as_array().unwrap().len(), 1);
        assert_eq!(body["snapshots"][0]["turn"], 1);
        assert_eq!(body["snapshots"][0]["pre_turn_tree_sha"], pre.tree_sha);

        // Peer router refuses snapshots/revert/fork on private chats (or non-machines).
        let peer = crate::http::peer_router(Arc::clone(&app));
        for (method, path) in [
            ("GET", format!("/sessions/{sid}/snapshots")),
            ("POST", format!("/sessions/{sid}/turns/1/revert")),
            ("POST", format!("/sessions/{sid}/fork")),
        ] {
            let (p_status, _) = send_json(peer.clone(), method, &path, None, Some(json!({}))).await;
            assert!(
                matches!(
                    p_status,
                    StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::CONFLICT
                ),
                "peer reached private chat {method} {path} with {p_status}"
            );
        }

        // Fork before `msg-3` leaves original chat untouched and clears resume ref.
        let (status, forked) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/fork"),
            Some("secret-token"),
            Some(json!({
                "request_id": "fork-req-1",
                "before_message_id": "msg-3",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{forked}");
        assert_eq!(forked["copied_messages"], 2);
        assert_eq!(forked["exclusive"], true);
        assert!(forked["session"].get("harness_session_ref").is_none());
        let forked_id = SessionId::parse(forked["session"]["id"].as_str().unwrap()).unwrap();
        assert_ne!(forked_id, sid);

        // Replaying the same request_id returns the stored receipt without creating a second fork.
        let (replay_status, replay_body) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/fork"),
            Some("secret-token"),
            Some(json!({
                "request_id": "fork-req-1",
                "before_message_id": "msg-3",
            })),
        )
        .await;
        assert_eq!(replay_status, StatusCode::OK);
        assert_eq!(
            replay_body["result"]["session"]["id"],
            forked_id.to_string()
        );

        // Edit file after turn -> revert without force returns 409 with modified_paths.
        fs::write(root.join("tracked.txt"), "manual user edit\n").unwrap();
        let (status, conflict) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/turns/1/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_only" })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
        assert_eq!(conflict["code"], "dirty_since_turn");
        assert_eq!(conflict["modified_paths"], json!(["tracked.txt"]));

        // `files_only` with `force: true` restores files while preserving transcript.
        let (status, reverted) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/turns/1/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_only", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{reverted}");
        assert_eq!(reverted["reverted"], true);
        assert_eq!(reverted["rewound"], false);
        assert_eq!(
            fs::read_to_string(root.join("tracked.txt")).unwrap(),
            "v1\n"
        );
        assert!(!root.join("turn1_new.txt").exists());
        assert_eq!(
            crate::supervisor::lock_recovering(&app.store)
                .session(&sid)
                .unwrap()
                .next_turn,
            2
        );

        // `files_and_rewind` with `force: true` rewinds the transcript before turn 1.
        let (status, rewound) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/turns/1/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_and_rewind", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{rewound}");
        assert_eq!(rewound["rewound"], true);
        assert_eq!(rewound["removed_events"], 5);
        assert_eq!(rewound["session"]["next_turn"], 1);
        assert!(rewound["session"].get("harness_session_ref").is_none());

        // Active Working chat refuses revert with 409.
        let working_id = seed_session(&app, root.to_path_buf(), SessionStatus::Working, false);
        let (status, _) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{working_id}/turns/1/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_only", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Synced chat refuses `files_and_rewind` with 409.
        let synced_id = seed_session(&app, root.to_path_buf(), SessionStatus::Stopped, true);
        let (status, _) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{synced_id}/turns/1/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_and_rewind", "force": true })),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Inclusive fork via HTTP keeps the target message too.
        let (status, inc_fork) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{synced_id}/fork"),
            Some("secret-token"),
            Some(json!({ "before_message_id": "msg-3", "exclusive": false })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{inc_fork}");
        assert_eq!(inc_fork["copied_messages"], 3);
        assert_eq!(inc_fork["exclusive"], false);
        assert!(inc_fork["session"].get("executor").is_none());

        // Validation and not-found edge cases.
        let (status, _) = send_json(
            router.clone(),
            "GET",
            "/sessions/not-a-uuid/snapshots",
            Some("secret-token"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let missing_id = SessionId::new();
        let (status, _) = send_json(
            router.clone(),
            "GET",
            &format!("/sessions/{missing_id}/snapshots"),
            Some("secret-token"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/turns/not-a-number/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_only" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let (status, _) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/turns/99/revert"),
            Some("secret-token"),
            Some(json!({ "mode": "files_only" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _) = send_json(
            router.clone(),
            "POST",
            &format!("/sessions/{sid}/fork"),
            Some("secret-token"),
            Some(json!({ "before_message_id": "   " })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let (status, _) = send_json(
            router,
            "POST",
            &format!("/sessions/{sid}/fork"),
            Some("secret-token"),
            Some(json!({ "before_message_id": "does-not-exist" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
