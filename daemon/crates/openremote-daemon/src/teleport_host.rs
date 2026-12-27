//! Git-backed teleport bundle exporter and importer on the host daemon.
//!
//! Exports tracked changes (`git diff --binary HEAD`), untracked non-ignored
//! files respecting `.gitignore`, and optional native App session files into an
//! integrity-checked [`TeleportBundle`]. Imports verify SHA-256 integrity, App
//! availability, base commit presence, and archive safety before applying onto
//! a clean target or onto a fresh branch in an isolated linked worktree when
//! the target working tree has uncommitted edits.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use openremote_cloud::teleport::{
    ApplyStrategy, ArchiveLimits, BUNDLE_VERSION, TargetEnvironment, TeleportBundle, TeleportError,
    TeleportPreflight, check_preflight, default_teleport_branch, gzip_compress,
    gzip_decompress_bounded, pack_tar_gz, unpack_tar_gz_safe, validate_archive_path,
};
use openremote_core::SessionId;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Error)]
pub enum TeleportHostError {
    #[error(transparent)]
    Teleport(#[from] TeleportError),
    #[error("folder is not inside a git working tree: {0}")]
    NotAGitRepo(PathBuf),
    #[error("repository has no commits yet - create an initial commit before teleporting")]
    UnbornHead,
    #[error("App '{0}' is not installed on this computer")]
    AppNotInstalled(String),
    #[error("target repository does not contain base commit {0} - fetch first")]
    BaseCommitMissing(String),
    #[error(
        "target working tree has uncommitted changes - enable fresh-branch import to avoid overwriting work"
    )]
    DirtyTarget,
    #[error("invalid teleport branch name: {0}")]
    InvalidBranchName(String),
    #[error("invalid worktree path: {0}")]
    InvalidWorktreeDir(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command failed: {0}")]
    Git(String),
}

/// Inputs for exporting a [`TeleportBundle`] from a local git repository.
#[derive(Clone, Debug)]
pub struct ExportRequest {
    pub repo_dir: PathBuf,
    pub chat_id: SessionId,
    pub harness_id: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub native_session_dir: Option<PathBuf>,
    pub limits: ArchiveLimits,
}

/// Inputs for importing a [`TeleportBundle`] onto a target repository.
#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub repo_dir: PathBuf,
    pub installed_harnesses: Vec<String>,
    pub native_session_dest: Option<PathBuf>,
    /// When true and the target working tree is dirty (or at a different HEAD),
    /// creates a fresh branch at `bundle.git_base_sha` (in an isolated linked
    /// worktree when dirty) so target work is never overwritten.
    pub create_branch_if_dirty: bool,
    /// Optional explicit branch name for fresh-branch import.
    pub branch_name: Option<String>,
    /// Optional explicit directory for the isolated worktree created when dirty.
    pub worktree_dir: Option<PathBuf>,
    pub limits: ArchiveLimits,
}

/// Summary returned after successfully importing a [`TeleportBundle`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub applied_dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub used_isolated_worktree: bool,
    pub applied_patch: bool,
    pub unpacked_files: Vec<PathBuf>,
    pub restored_session_files: Vec<PathBuf>,
}

fn git_command(dir: &Path, args: &[&str]) -> tokio::process::Command {
    let settings = [
        "-c",
        "core.untrackedCache=false",
        "-c",
        "core.autocrlf=false",
        "-c",
        "core.safecrlf=false",
        // A person can have it on. A forced checkout would then discard what
        // is not committed in the repositories inside this one.
        "-c",
        "submodule.recurse=false",
    ];
    let cmd = openremote_machine::git::command("git", dir, &[&settings[..], args].concat());
    let mut cmd = tokio::process::Command::from(cmd);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        cmd.creation_flags(openremote_harness::creation_flags());
    }
    cmd
}

async fn run_git(dir: &Path, args: &[&str]) -> Result<std::process::Output, TeleportHostError> {
    let output = git_command(dir, args).output().await?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            format!("git {} exited with {}", args.join(" "), output.status)
        } else {
            stderr
        };
        return Err(TeleportHostError::Git(detail));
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

async fn resolve_repo_root(dir: &Path) -> Result<PathBuf, TeleportHostError> {
    let refused = || TeleportHostError::NotAGitRepo(dir.to_path_buf());
    let root = crate::git_place::root(dir).filter(|_| dir.is_dir());
    let root = root.ok_or_else(refused)?;
    let inside = git_command(&root, &["rev-parse", "--is-inside-work-tree"])
        .output()
        .await?;
    if !inside.status.success() || String::from_utf8_lossy(&inside.stdout).trim() != "true" {
        return Err(refused());
    }
    let top = run_git(&root, &["rev-parse", "--show-toplevel"]).await?;
    let raw = String::from_utf8_lossy(&top.stdout).trim().to_string();
    if raw.is_empty() {
        return Err(refused());
    }
    let top = normalize_git_path(&raw);
    // A repository's settings can put its files in another folder.
    if std::fs::canonicalize(&top)? != std::fs::canonicalize(&root)? {
        return Err(refused());
    }
    Ok(top)
}

/// Validate a branch name before passing it to `git checkout -b` or `git worktree add -b`.
pub fn validate_branch_name(raw: &str) -> Result<String, TeleportHostError> {
    let name = raw.trim();
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('-')
        || name.ends_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.to_ascii_lowercase().ends_with(".lock")
        || !name.bytes().all(
            |b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' | b'/'),
        )
    {
        return Err(TeleportHostError::InvalidBranchName(raw.to_string()));
    }
    for segment in name.split('/') {
        if segment.is_empty()
            || segment.starts_with('.')
            || segment.ends_with('.')
            || segment.to_ascii_lowercase().ends_with(".lock")
        {
            return Err(TeleportHostError::InvalidBranchName(raw.to_string()));
        }
    }
    Ok(name.to_string())
}

/// Validates a caller-supplied isolated worktree destination path: rejects
/// empty paths, `..` traversal components, `.git` components, symlink targets,
/// and existing non-empty directories.
pub fn validate_worktree_dir(dir: &Path) -> Result<(), TeleportHostError> {
    if dir.as_os_str().is_empty() {
        return Err(TeleportHostError::InvalidWorktreeDir(
            "worktree directory cannot be empty".into(),
        ));
    }
    for comp in dir.components() {
        match comp {
            std::path::Component::ParentDir => {
                return Err(TeleportHostError::InvalidWorktreeDir(format!(
                    "parent traversal '..' is not allowed: {}",
                    dir.display()
                )));
            }
            std::path::Component::Normal(seg) if seg.eq_ignore_ascii_case(".git") => {
                return Err(TeleportHostError::InvalidWorktreeDir(format!(
                    "'.git' segment is not allowed: {}",
                    dir.display()
                )));
            }
            _ => {}
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() {
            return Err(TeleportHostError::InvalidWorktreeDir(format!(
                "worktree target cannot be a symlink: {}",
                dir.display()
            )));
        }
        if !meta.is_dir() {
            return Err(TeleportHostError::InvalidWorktreeDir(format!(
                "worktree target exists and is not a directory: {}",
                dir.display()
            )));
        }
        if std::fs::read_dir(dir)?.next().is_some() {
            return Err(TeleportHostError::InvalidWorktreeDir(format!(
                "worktree target directory must be empty: {}",
                dir.display()
            )));
        }
    }
    Ok(())
}

fn collect_regular_files(
    base: &Path,
    rel_dir: &Path,
    out: &mut Vec<PathBuf>,
    max_entries: usize,
) -> Result<(), TeleportHostError> {
    let dir = if rel_dir.as_os_str().is_empty() {
        base.to_path_buf()
    } else {
        base.join(rel_dir)
    };
    let mut entries: Vec<std::fs::DirEntry> =
        std::fs::read_dir(&dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let rel = if rel_dir.as_os_str().is_empty() {
            PathBuf::from(&name)
        } else {
            rel_dir.join(&name)
        };
        let meta = std::fs::symlink_metadata(entry.path())?;
        if meta.file_type().is_symlink() {
            return Err(TeleportError::UnsupportedEntryType {
                path: rel.display().to_string(),
                kind: "symlink".into(),
            }
            .into());
        }
        if meta.is_dir() {
            if name
                .to_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(".git"))
            {
                continue;
            }
            collect_regular_files(base, &rel, out, max_entries)?;
        } else if meta.is_file() {
            if out.len() >= max_entries {
                return Err(TeleportError::TooManyEntries { limit: max_entries }.into());
            }
            out.push(rel);
        }
    }
    Ok(())
}

/// Export tracked changes (`git diff --binary HEAD`), untracked non-ignored
/// files (respecting `.gitignore`), and optional native App session files into
/// a sealed [`TeleportBundle`].
pub async fn export_teleport_bundle(
    req: ExportRequest,
) -> Result<TeleportBundle, TeleportHostError> {
    let repo_root = resolve_repo_root(&req.repo_dir).await?;

    let head_out = git_command(&repo_root, &["rev-parse", "--verify", "-q", "HEAD"])
        .output()
        .await?;
    if !head_out.status.success() {
        return Err(TeleportHostError::UnbornHead);
    }
    let git_base_sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

    let branch_out = git_command(&repo_root, &["symbolic-ref", "--short", "-q", "HEAD"])
        .output()
        .await?;
    let git_branch = if branch_out.status.success() {
        let b = String::from_utf8_lossy(&branch_out.stdout)
            .trim()
            .to_string();
        (!b.is_empty()).then_some(b)
    } else {
        None
    };

    // Capture both staged and unstaged tracked changes against HEAD.
    let diff_out = run_git(&repo_root, &["diff", "--binary", "HEAD"]).await?;
    let git_patch_gz = if diff_out.stdout.is_empty() {
        None
    } else {
        if (diff_out.stdout.len() as u64) > req.limits.max_uncompressed_bytes {
            return Err(TeleportError::ArchiveTooLarge {
                limit: req.limits.max_uncompressed_bytes,
            }
            .into());
        }
        Some(gzip_compress(&diff_out.stdout)?)
    };

    // List untracked non-ignored files respecting `.gitignore`.
    let ls_out = run_git(
        &repo_root,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
    .await?;
    let mut untracked_paths = Vec::new();
    for raw in ls_out.stdout.split(|&b| b == 0) {
        if raw.is_empty() {
            continue;
        }
        let s = std::str::from_utf8(raw).map_err(|_| {
            TeleportError::UnsafeArchivePath(String::from_utf8_lossy(raw).into_owned())
        })?;
        let rel = validate_archive_path(s)?;
        untracked_paths.push(rel);
    }
    untracked_paths.sort();
    let untracked_tar_gz = if untracked_paths.is_empty() {
        None
    } else {
        Some(pack_tar_gz(&repo_root, &untracked_paths, &req.limits)?)
    };

    let native_session_archive_gz = match &req.native_session_dir {
        Some(dir) if dir.is_dir() => {
            let mut files = Vec::new();
            collect_regular_files(dir, Path::new(""), &mut files, req.limits.max_entries)?;
            if files.is_empty() {
                None
            } else {
                Some(pack_tar_gz(dir, &files, &req.limits)?)
            }
        }
        _ => None,
    };

    let mut bundle = TeleportBundle {
        version: BUNDLE_VERSION,
        chat_id: req.chat_id,
        harness_id: req.harness_id,
        model: req.model,
        effort: req.effort,
        permission_mode: req.permission_mode,
        git_base_sha,
        git_branch,
        git_patch_gz,
        untracked_tar_gz,
        native_session_archive_gz,
        bundle_sha256: String::new(),
    };
    bundle.seal()?;
    Ok(bundle)
}

async fn probe_target_env(
    repo_root: &Path,
    base_sha: &str,
    installed_harnesses: &[String],
) -> Result<TargetEnvironment, TeleportHostError> {
    let commit_spec = format!("{base_sha}^{{commit}}");
    let commit_ok = git_command(repo_root, &["cat-file", "-e", &commit_spec])
        .output()
        .await?
        .status
        .success();

    let head_out = git_command(repo_root, &["rev-parse", "--verify", "-q", "HEAD"])
        .output()
        .await?;
    let target_head_sha = if head_out.status.success() {
        let sha = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
        (!sha.is_empty()).then_some(sha)
    } else {
        None
    };

    let status_out = run_git(
        repo_root,
        &["status", "--porcelain", "--untracked-files=normal"],
    )
    .await?;
    let target_working_tree_dirty = !status_out.stdout.is_empty();

    Ok(TargetEnvironment {
        installed_harnesses: installed_harnesses.to_vec(),
        base_commit_present: commit_ok,
        target_head_sha,
        target_working_tree_dirty,
    })
}

/// Inspect a target repository and return [`TeleportPreflight`] before import.
pub async fn preflight_teleport_target(
    repo_dir: &Path,
    bundle: &TeleportBundle,
    installed_harnesses: &[String],
) -> Result<TeleportPreflight, TeleportHostError> {
    let repo_root = resolve_repo_root(repo_dir).await?;
    let env = probe_target_env(&repo_root, &bundle.git_base_sha, installed_harnesses).await?;
    Ok(check_preflight(bundle, &env))
}

async fn branch_exists(repo_root: &Path, branch: &str) -> Result<bool, TeleportHostError> {
    let full = format!("refs/heads/{branch}");
    let out = git_command(repo_root, &["show-ref", "--verify", "--quiet", &full])
        .output()
        .await?;
    Ok(out.status.success())
}

async fn pick_unique_branch(repo_root: &Path, base: &str) -> Result<String, TeleportHostError> {
    let base = validate_branch_name(base)?;
    if !branch_exists(repo_root, &base).await? {
        return Ok(base);
    }
    for n in 2..=100 {
        let candidate = format!("{base}-{n}");
        if !branch_exists(repo_root, &candidate).await? {
            return Ok(candidate);
        }
    }
    Err(TeleportHostError::Git(format!(
        "could not find a free branch name starting from '{base}'"
    )))
}

fn default_worktree_dir(repo_root: &Path, chat_id: &SessionId) -> PathBuf {
    let parent = repo_root
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let base_name = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo");
    let short: String = chat_id.to_string().chars().take(8).collect();
    let initial = parent.join(format!("{base_name}-teleport-{short}"));
    if !initial.exists() {
        return initial;
    }
    parent.join(format!(
        "{base_name}-teleport-{short}-{}",
        uuid::Uuid::new_v4()
    ))
}

async fn apply_git_patch(dir: &Path, patch: &[u8]) -> Result<(), TeleportHostError> {
    for args in [
        &["apply", "--check", "--binary", "--whitespace=nowarn"][..],
        &["apply", "--binary", "--whitespace=nowarn"][..],
    ] {
        let mut child = git_command(dir, args).stdin(Stdio::piped()).spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(patch).await?;
            stdin.shutdown().await?;
        }
        let output = child.wait_with_output().await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(TeleportHostError::Git(if stderr.is_empty() {
                format!("git {} failed with {}", args.join(" "), output.status)
            } else {
                stderr
            }));
        }
    }
    Ok(())
}

/// Verify and import `bundle` into `req.repo_dir`.
///
/// If the target working tree is dirty and `req.create_branch_if_dirty` is
/// `true`, creates a fresh branch at `bundle.git_base_sha` inside an isolated
/// linked worktree so uncommitted edits in `req.repo_dir` stay untouched.
pub async fn import_teleport_bundle(
    bundle: &TeleportBundle,
    req: ImportRequest,
) -> Result<ImportReport, TeleportHostError> {
    // Always verify integrity before touching git or the filesystem.
    bundle.verify_integrity()?;

    if !req
        .installed_harnesses
        .iter()
        .any(|id| id == &bundle.harness_id)
    {
        return Err(TeleportHostError::AppNotInstalled(
            bundle.harness_id.clone(),
        ));
    }

    let repo_root = resolve_repo_root(&req.repo_dir).await?;
    let env = probe_target_env(&repo_root, &bundle.git_base_sha, &req.installed_harnesses).await?;
    if !env.base_commit_present {
        return Err(TeleportHostError::BaseCommitMissing(
            bundle.git_base_sha.clone(),
        ));
    }

    let preflight = check_preflight(bundle, &env);
    let strategy = preflight
        .apply_strategy
        .ok_or_else(|| TeleportHostError::Git(preflight.blockers.join("; ")))?;

    if let Some(wt) = &req.worktree_dir {
        validate_worktree_dir(wt)?;
    }

    let previous_ref = run_git(&repo_root, &["symbolic-ref", "--short", "HEAD"])
        .await
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    let previous_head = run_git(&repo_root, &["rev-parse", "HEAD"])
        .await
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let (applied_dir, branch, used_isolated_worktree) = match strategy {
        ApplyStrategy::InPlace => {
            if let Some(explicit) = &req.branch_name {
                let branch = validate_branch_name(explicit)?;
                if let Some(wt) = &req.worktree_dir {
                    let wt_str = wt.to_string_lossy().into_owned();
                    run_git(
                        &repo_root,
                        &[
                            "worktree",
                            "add",
                            "-b",
                            &branch,
                            &wt_str,
                            &bundle.git_base_sha,
                        ],
                    )
                    .await?;
                    (wt.clone(), Some(branch), true)
                } else {
                    run_git(
                        &repo_root,
                        &["checkout", "-b", &branch, &bundle.git_base_sha],
                    )
                    .await?;
                    (repo_root.clone(), Some(branch), false)
                }
            } else {
                (repo_root.clone(), None, false)
            }
        }
        ApplyStrategy::FreshBranch {
            suggested_branch,
            isolate_worktree,
            ..
        } => {
            if isolate_worktree && !req.create_branch_if_dirty {
                return Err(TeleportHostError::DirtyTarget);
            }
            let branch = match &req.branch_name {
                Some(explicit) => validate_branch_name(explicit)?,
                None => pick_unique_branch(&repo_root, &suggested_branch).await?,
            };
            if isolate_worktree || req.worktree_dir.is_some() {
                let wt = req
                    .worktree_dir
                    .clone()
                    .unwrap_or_else(|| default_worktree_dir(&repo_root, &bundle.chat_id));
                validate_worktree_dir(&wt)?;
                let wt_str = wt.to_string_lossy().into_owned();
                run_git(
                    &repo_root,
                    &[
                        "worktree",
                        "add",
                        "-b",
                        &branch,
                        &wt_str,
                        &bundle.git_base_sha,
                    ],
                )
                .await?;
                (wt, Some(branch), true)
            } else {
                run_git(
                    &repo_root,
                    &["checkout", "-b", &branch, &bundle.git_base_sha],
                )
                .await?;
                (repo_root.clone(), Some(branch), false)
            }
        }
    };

    let apply_result: Result<(bool, Vec<PathBuf>, Vec<PathBuf>), TeleportHostError> = async {
        let applied_patch = if let Some(patch_gz) = &bundle.git_patch_gz {
            let patch = gzip_decompress_bounded(patch_gz, req.limits.max_uncompressed_bytes)?;
            if patch.is_empty() {
                false
            } else {
                apply_git_patch(&applied_dir, &patch).await?;
                true
            }
        } else {
            false
        };

        let unpacked_files = if let Some(tar_gz) = &bundle.untracked_tar_gz {
            unpack_tar_gz_safe(tar_gz, &applied_dir, &req.limits)?
        } else {
            Vec::new()
        };

        let restored_session_files =
            match (&bundle.native_session_archive_gz, &req.native_session_dest) {
                (Some(archive), Some(dest)) => unpack_tar_gz_safe(archive, dest, &req.limits)?,
                _ => Vec::new(),
            };

        Ok((applied_patch, unpacked_files, restored_session_files))
    }
    .await;

    let (applied_patch, unpacked_files, restored_session_files) = match apply_result {
        Ok(parts) => parts,
        Err(err) => {
            // Roll back any newly created worktree or branch so a failed
            // patch/unpack never leaves orphaned git state behind.
            if used_isolated_worktree {
                let wt_str = applied_dir.to_string_lossy().into_owned();
                let _ = run_git(&repo_root, &["worktree", "remove", "--force", &wt_str]).await;
                let _ = std::fs::remove_dir_all(&applied_dir);
                if let Some(created_branch) = &branch {
                    let _ = run_git(&repo_root, &["branch", "-D", created_branch]).await;
                }
            } else if let Some(created_branch) = &branch {
                let restore_target = previous_ref.as_deref().or(previous_head.as_deref());
                if let Some(target) = restore_target {
                    let _ = run_git(&repo_root, &["checkout", "--force", target]).await;
                }
                let _ = run_git(&repo_root, &["branch", "-D", created_branch]).await;
            }
            return Err(err);
        }
    };

    Ok(ImportReport {
        applied_dir,
        branch,
        used_isolated_worktree,
        applied_patch,
        unpacked_files,
        restored_session_files,
    })
}

/// Ensure the helper name `default_teleport_branch` stays accessible to callers
/// configuring explicit branch names.
pub fn suggested_branch_for_chat(chat_id: &SessionId) -> String {
    default_teleport_branch(chat_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;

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

    fn init_pair() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source");
        let dst = tmp.path().join("target");
        fs::create_dir_all(&src).unwrap();
        run_git_sync(&src, &["init"]);
        run_git_sync(&src, &["config", "user.name", "Test"]);
        run_git_sync(&src, &["config", "user.email", "test@example.com"]);
        run_git_sync(&src, &["config", "core.autocrlf", "false"]);
        fs::write(src.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::write(src.join("tracked.txt"), "line1\nline2\n").unwrap();
        run_git_sync(&src, &["add", "."]);
        run_git_sync(&src, &["commit", "-m", "base"]);

        run_git_sync(
            tmp.path(),
            &[
                "clone",
                "-c",
                "core.autocrlf=false",
                src.to_string_lossy().as_ref(),
                dst.to_string_lossy().as_ref(),
            ],
        );
        run_git_sync(&dst, &["config", "core.autocrlf", "false"]);
        (tmp, src, dst)
    }

    #[tokio::test]
    async fn export_and_import_round_trip_tracked_untracked_and_session_ignoring_gitignored() {
        let (tmp, src, dst) = init_pair();

        // Modify tracked file (LF preserved even if autocrlf is enabled on repo),
        // add untracked non-ignored file, add ignored file, and add native session file.
        run_git_sync(&src, &["config", "core.autocrlf", "true"]);
        run_git_sync(&dst, &["config", "core.autocrlf", "true"]);
        fs::write(src.join("tracked.txt"), "line1\nupdated from source\n").unwrap();
        fs::create_dir_all(src.join("notes")).unwrap();
        fs::write(src.join("notes/plan.md"), "# Plan\nkeep me\n").unwrap();
        fs::write(src.join("debug.log"), "ignored log must not travel\n").unwrap();
        fs::create_dir_all(src.join("target")).unwrap();
        fs::write(src.join("target/build.out"), "ignored artifact").unwrap();

        let session_src = tmp.path().join("native-src");
        let session_dst = tmp.path().join("native-dst");
        fs::create_dir_all(&session_src).unwrap();
        fs::write(session_src.join("transcript.jsonl"), "{\"seq\":0}\n").unwrap();

        let chat_id = SessionId::new();
        let bundle = export_teleport_bundle(ExportRequest {
            repo_dir: src.clone(),
            chat_id,
            harness_id: "claude".into(),
            model: Some("sonnet".into()),
            effort: Some("high".into()),
            permission_mode: Some("default".into()),
            native_session_dir: Some(session_src),
            limits: ArchiveLimits::default(),
        })
        .await
        .unwrap();

        assert!(bundle.verify_integrity().is_ok());
        assert!(bundle.git_patch_gz.is_some());
        assert!(bundle.untracked_tar_gz.is_some());
        assert!(bundle.native_session_archive_gz.is_some());

        let preflight = preflight_teleport_target(&dst, &bundle, &["claude".into()])
            .await
            .unwrap();
        assert!(preflight.ready);
        assert_eq!(preflight.apply_strategy, Some(ApplyStrategy::InPlace));

        let report = import_teleport_bundle(
            &bundle,
            ImportRequest {
                repo_dir: dst.clone(),
                installed_harnesses: vec!["claude".into()],
                native_session_dest: Some(session_dst.clone()),
                create_branch_if_dirty: true,
                branch_name: None,
                worktree_dir: None,
                limits: ArchiveLimits::default(),
            },
        )
        .await
        .unwrap();

        assert_eq!(
            fs::canonicalize(&report.applied_dir).unwrap(),
            fs::canonicalize(&dst).unwrap()
        );
        assert!(!report.used_isolated_worktree);
        assert!(report.applied_patch);
        assert_eq!(report.unpacked_files, vec![PathBuf::from("notes/plan.md")]);
        assert_eq!(
            report.restored_session_files,
            vec![PathBuf::from("transcript.jsonl")]
        );
        assert_eq!(
            fs::read_to_string(dst.join("tracked.txt")).unwrap(),
            "line1\nupdated from source\n"
        );
        assert_eq!(
            fs::read_to_string(dst.join("notes/plan.md")).unwrap(),
            "# Plan\nkeep me\n"
        );
        assert!(!dst.join("debug.log").exists());
        assert!(!dst.join("target/build.out").exists());
        assert_eq!(
            fs::read_to_string(session_dst.join("transcript.jsonl")).unwrap(),
            "{\"seq\":0}\n"
        );
    }

    #[tokio::test]
    async fn dirty_target_refuses_in_place_and_applies_safely_on_fresh_branch_worktree() {
        let (tmp, src, dst) = init_pair();

        fs::write(src.join("tracked.txt"), "teleported edit\n").unwrap();
        fs::write(src.join("incoming.txt"), "new untracked file\n").unwrap();
        let chat_id = SessionId::new();
        let bundle = export_teleport_bundle(ExportRequest {
            repo_dir: src.clone(),
            chat_id,
            harness_id: "claude".into(),
            model: None,
            effort: None,
            permission_mode: None,
            native_session_dir: None,
            limits: ArchiveLimits::default(),
        })
        .await
        .unwrap();

        // Dirty the target working tree before import.
        fs::write(dst.join("tracked.txt"), "target local uncommitted work\n").unwrap();
        fs::write(dst.join("local_only.txt"), "do not clobber\n").unwrap();

        // Refused when `create_branch_if_dirty` is false.
        let refused = import_teleport_bundle(
            &bundle,
            ImportRequest {
                repo_dir: dst.clone(),
                installed_harnesses: vec!["claude".into()],
                native_session_dest: None,
                create_branch_if_dirty: false,
                branch_name: None,
                worktree_dir: None,
                limits: ArchiveLimits::default(),
            },
        )
        .await;
        assert!(matches!(refused, Err(TeleportHostError::DirtyTarget)));
        assert_eq!(
            fs::read_to_string(dst.join("tracked.txt")).unwrap(),
            "target local uncommitted work\n"
        );

        // With `create_branch_if_dirty = true`, creates a fresh branch in an
        // isolated worktree and leaves the dirty target checkout untouched.
        let wt_dest = tmp.path().join("teleported-wt");
        let report = import_teleport_bundle(
            &bundle,
            ImportRequest {
                repo_dir: dst.clone(),
                installed_harnesses: vec!["claude".into()],
                native_session_dest: None,
                create_branch_if_dirty: true,
                branch_name: None,
                worktree_dir: Some(wt_dest.clone()),
                limits: ArchiveLimits::default(),
            },
        )
        .await
        .unwrap();

        assert!(report.used_isolated_worktree);
        assert_eq!(
            fs::canonicalize(&report.applied_dir).unwrap(),
            fs::canonicalize(&wt_dest).unwrap()
        );
        let branch = report.branch.expect("fresh branch created");
        assert!(branch.starts_with("teleport/"));
        assert_eq!(
            run_git_sync(&wt_dest, &["branch", "--show-current"]),
            branch
        );

        // Isolated worktree has the teleported state cleanly applied.
        assert_eq!(
            fs::read_to_string(wt_dest.join("tracked.txt")).unwrap(),
            "teleported edit\n"
        );
        assert_eq!(
            fs::read_to_string(wt_dest.join("incoming.txt")).unwrap(),
            "new untracked file\n"
        );

        // Original dirty target working tree was not touched at all.
        assert_eq!(
            fs::read_to_string(dst.join("tracked.txt")).unwrap(),
            "target local uncommitted work\n"
        );
        assert_eq!(
            fs::read_to_string(dst.join("local_only.txt")).unwrap(),
            "do not clobber\n"
        );
        assert!(!dst.join("incoming.txt").exists());
    }

    #[tokio::test]
    async fn import_rejects_tampered_bundle_missing_app_and_missing_base_commit() {
        let (_tmp, src, dst) = init_pair();

        // Advance source by one unpushed commit that target does not have.
        fs::write(src.join("tracked.txt"), "unpushed commit\n").unwrap();
        run_git_sync(&src, &["add", "tracked.txt"]);
        run_git_sync(&src, &["commit", "-m", "unpushed"]);
        let bundle = export_teleport_bundle(ExportRequest {
            repo_dir: src.clone(),
            chat_id: SessionId::new(),
            harness_id: "claude".into(),
            model: None,
            effort: None,
            permission_mode: None,
            native_session_dir: None,
            limits: ArchiveLimits::default(),
        })
        .await
        .unwrap();

        // Missing App refused with "App" wording.
        let missing_app = import_teleport_bundle(
            &bundle,
            ImportRequest {
                repo_dir: dst.clone(),
                installed_harnesses: vec!["codex".into()],
                native_session_dest: None,
                create_branch_if_dirty: true,
                branch_name: None,
                worktree_dir: None,
                limits: ArchiveLimits::default(),
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(missing_app, TeleportHostError::AppNotInstalled(_)));
        assert!(missing_app.to_string().contains("App 'claude'"));

        // Missing base commit refused.
        let missing_commit = import_teleport_bundle(
            &bundle,
            ImportRequest {
                repo_dir: dst.clone(),
                installed_harnesses: vec!["claude".into()],
                native_session_dest: None,
                create_branch_if_dirty: true,
                branch_name: None,
                worktree_dir: None,
                limits: ArchiveLimits::default(),
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            missing_commit,
            TeleportHostError::BaseCommitMissing(_)
        ));

        // Tampered bundle refused before touching repo.
        let mut tampered = bundle;
        tampered.model = Some("evil".into());
        let bad = import_teleport_bundle(
            &tampered,
            ImportRequest {
                repo_dir: dst,
                installed_harnesses: vec!["claude".into()],
                native_session_dest: None,
                create_branch_if_dirty: true,
                branch_name: None,
                worktree_dir: None,
                limits: ArchiveLimits::default(),
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            bad,
            TeleportHostError::Teleport(TeleportError::IntegrityMismatch { .. })
        ));
    }

    #[test]
    fn branch_name_validation_blocks_bad_refs() {
        assert!(validate_branch_name("teleport/1234abcd").is_ok());
        for bad in [
            "",
            "-flag",
            "/leading",
            "trailing/",
            "a//b",
            "a..b",
            "bad.lock",
            "a@{0}",
            "has space",
            "a\\b",
        ] {
            assert!(
                validate_branch_name(bad).is_err(),
                "expected err for {bad:?}"
            );
        }
    }

    #[test]
    fn worktree_dir_validation_blocks_traversal_git_and_non_empty() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(validate_worktree_dir(Path::new("")).is_err());
        assert!(validate_worktree_dir(Path::new("../escape")).is_err());
        assert!(validate_worktree_dir(&tmp.path().join(".git/wt")).is_err());

        let non_empty = tmp.path().join("occupied");
        fs::create_dir_all(&non_empty).unwrap();
        fs::write(non_empty.join("file.txt"), "x").unwrap();
        assert!(validate_worktree_dir(&non_empty).is_err());

        let fresh = tmp.path().join("fresh-wt");
        assert!(validate_worktree_dir(&fresh).is_ok());
    }

    #[tokio::test]
    async fn failed_patch_rolls_back_newly_created_worktree_and_branch() {
        let (tmp, src, dst) = init_pair();

        // Dirty target so import creates an isolated worktree + fresh branch.
        fs::write(dst.join("tracked.txt"), "local dirty\n").unwrap();

        let chat_id = SessionId::new();
        let mut bundle = export_teleport_bundle(ExportRequest {
            repo_dir: src.clone(),
            chat_id,
            harness_id: "claude".into(),
            model: None,
            effort: None,
            permission_mode: None,
            native_session_dir: None,
            limits: ArchiveLimits::default(),
        })
        .await
        .unwrap();

        // Replace git_patch_gz with an unapplicable patch and reseal integrity.
        let bad_patch = b"diff --git a/no_such.txt b/no_such.txt\n--- a/no_such.txt\n+++ b/no_such.txt\n@@ -1 +1 @@\n-old\n+new\n";
        bundle.git_patch_gz = Some(gzip_compress(bad_patch).unwrap());
        bundle.bundle_sha256 = bundle.compute_sha256();

        let wt_dest = tmp.path().join("rollback-wt");
        let branch_name = "teleport/rollback-test";
        let res = import_teleport_bundle(
            &bundle,
            ImportRequest {
                repo_dir: dst.clone(),
                installed_harnesses: vec!["claude".into()],
                native_session_dest: None,
                create_branch_if_dirty: true,
                branch_name: Some(branch_name.into()),
                worktree_dir: Some(wt_dest.clone()),
                limits: ArchiveLimits::default(),
            },
        )
        .await;
        assert!(res.is_err(), "corrupt patch must fail import");
        assert!(
            !wt_dest.exists(),
            "failed import must clean up newly created worktree directory"
        );
        let branches = run_git_sync(&dst, &["branch", "--list", branch_name]);
        assert!(
            branches.trim().is_empty(),
            "failed import must delete newly created branch; found: {branches}"
        );
    }

    /// Taking a failed import back forces a checkout, which would reach into
    /// submodules for a person who has `submodule.recurse` on.
    #[tokio::test]
    async fn a_failed_import_leaves_unsaved_work_in_a_submodule_alone() {
        let (tmp, src, dst) = init_pair();
        let lib = tmp.path().join("lib");
        fs::create_dir(&lib).unwrap();
        run_git_sync(&lib, &["init"]);
        fs::write(lib.join("a.txt"), "one\n").unwrap();
        run_git_sync(&lib, &["add", "."]);
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        run_git_sync(&lib, &[&who[..], &["commit", "-m", "lib"]].concat());
        let from = lib.to_string_lossy().replace('\\', "/");
        let add = [
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            &from,
        ];
        run_git_sync(&dst, &[&add[..], &["lib"]].concat());
        run_git_sync(&dst, &[&who[..], &["commit", "-m", "with lib"]].concat());
        run_git_sync(&dst, &["config", "submodule.recurse", "true"]);
        let unsaved = dst.join("lib/a.txt");
        fs::write(&unsaved, "unsaved\n").unwrap();

        let mut bundle = export_teleport_bundle(ExportRequest {
            repo_dir: src,
            chat_id: SessionId::new(),
            harness_id: "claude".into(),
            model: None,
            effort: None,
            permission_mode: None,
            native_session_dir: None,
            limits: ArchiveLimits::default(),
        })
        .await
        .unwrap();
        bundle.git_patch_gz = Some(gzip_compress(b"not a patch\n").unwrap());
        bundle.bundle_sha256 = bundle.compute_sha256();
        let import = ImportRequest {
            repo_dir: dst.clone(),
            installed_harnesses: vec!["claude".into()],
            native_session_dest: None,
            create_branch_if_dirty: false,
            branch_name: Some("teleport/failed".into()),
            worktree_dir: None,
            limits: ArchiveLimits::default(),
        };
        assert!(import_teleport_bundle(&bundle, import).await.is_err());
        let branches = run_git_sync(&dst, &["branch", "--list", "teleport/failed"]);
        assert_eq!(branches.trim(), "");
        assert_eq!(fs::read_to_string(&unsaved).unwrap(), "unsaved\n");
    }
}
