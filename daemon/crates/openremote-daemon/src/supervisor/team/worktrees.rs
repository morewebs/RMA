//! Git's records of RMA's own worktrees.
//!
//! Git keeps a record of each linked worktree in the repository it belongs
//! to: a folder `<common dir>/worktrees/<name>` with the worktree's HEAD,
//! index and lock, and a `gitdir` file naming the worktree's own `.git`.
//! RMA forgets the record of a worktree it removes, and only that one: a
//! repository-wide `git worktree prune` would also forget the user's own
//! worktrees whose folders are not there right now (a drive that is not
//! plugged in), with their HEAD and history.

use std::path::{Component, Path, PathBuf};

use super::run_git_in_main;

/// Git's record of the worktree at `wt_path` in `repo`, if it keeps one.
///
/// Found from the worktree's `.git` file while the folder is there, else
/// among the repository's records. A record is taken only when it names
/// `wt_path`: never another worktree's, the user's own included.
pub(super) async fn record_of(repo: &Path, wt_path: &Path) -> Option<PathBuf> {
    if let Some(record) = record_from_dotgit(wt_path) {
        return Some(record);
    }
    let common = common_dir(repo).await?;
    let entries = std::fs::read_dir(common.join("worktrees")).ok()?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .find(|record| names(record, wt_path))
}

/// Forget the worktree at `wt_path` in `repo`: delete git's record of it,
/// lock and all. What is in the folder is not touched.
pub(super) async fn forget(repo: &Path, wt_path: &Path) {
    if let Some(record) = record_of(repo, wt_path).await {
        forget_record(&record);
    }
}

/// Delete a record [`record_of`] found.
pub(super) fn forget_record(record: &Path) {
    if let Err(e) = std::fs::remove_dir_all(record) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "openremote-daemon: could not remove git's record of a worktree at {}: {e}",
                record.display()
            );
        }
    }
}

/// The record a worktree's `.git` file points at, when it names the
/// worktree back.
fn record_from_dotgit(wt_path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(wt_path.join(".git")).ok()?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let record = resolve(wt_path, Path::new(target));
    let in_records = record
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "worktrees");
    (in_records && names(&record, wt_path)).then_some(record)
}

/// The folder git keeps a repository's shared data in (`.git` of its main
/// worktree).
async fn common_dir(repo: &Path) -> Option<PathBuf> {
    let said = run_git_in_main(repo, &["rev-parse", "--git-common-dir"])
        .await
        .ok()?;
    let said = said.trim();
    (!said.is_empty()).then(|| resolve(repo, Path::new(said)))
}

/// Whether the record at `record` names the worktree at `wt_path`.
fn names(record: &Path, wt_path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(record.join("gitdir")) else {
        return false;
    };
    let named = resolve(record, Path::new(text.trim()));
    same_place(&named, &wt_path.join(".git"))
}

/// `path` read from a file in `base` (git may write either kind).
fn resolve(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        lexical(path)
    } else {
        lexical(&base.join(path))
    }
}

/// A path with `.` and `..` worked out by its words alone.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(part);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether two paths name one place, however each is spelled: git writes
/// forward slashes and real paths, RMA keeps them as it made them.
pub(super) fn same_place(a: &Path, b: &Path) -> bool {
    place_key(a) == place_key(b)
}

/// A path as a comparable string: its longest part that exists resolved
/// (links, short names, case as stored), the rest appended as written.
pub(super) fn place_key(path: &Path) -> String {
    let path = lexical(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    let mut full = loop {
        match std::fs::canonicalize(existing) {
            Ok(real) => break real,
            Err(_) => match (existing.parent(), existing.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_os_string());
                    existing = parent;
                }
                _ => break existing.to_path_buf(),
            },
        }
    };
    for name in rest.iter().rev() {
        full.push(name);
    }
    let text = full.to_string_lossy().replace('\\', "/");
    let text = match text.strip_prefix("//?/UNC/") {
        Some(share) => format!("//{share}"),
        None => text.strip_prefix("//?/").unwrap_or(&text).to_string(),
    };
    let text = text.trim_end_matches('/').to_string();
    if cfg!(any(windows, target_os = "macos")) {
        text.to_lowercase()
    } else {
        text
    }
}
