//! A chat's own git: the worktree a new chat can start in, and what the
//! console's Git panel does with a chat's folder (its status, the real diff,
//! commit, push and a GitHub pull request).
//!
//! Every route takes the chat's own folder and never a path. Git runs as a
//! subprocess with a deadline and bounded output, never with a terminal (a
//! missing credential fails fast in git's own words instead of waiting for a
//! prompt nobody sees), and never with `--force`. Commit messages and pull
//! request bodies travel on stdin, never in argv.
//!
//! A chat's worktree lives in `<data>/chat-worktrees`, apart from the
//! `<data>/worktrees` folder whose clean-up belongs to team workers, and is
//! recorded in `<data>/chat-worktrees.json` so `Session` itself never
//! changes shape.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::{Session, SessionId, SessionStatus};
use openremote_machine::git::{Links, in_main};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::app::App;

/// Where chat worktrees live under the data folder.
pub const WORKTREE_DIR: &str = "chat-worktrees";
/// The record of every chat worktree on this machine.
const RECORDS_FILE: &str = "chat-worktrees.json";
/// Branches RMA makes for chats start with this.
pub const BRANCH_PREFIX: &str = "rma/chat-";

const READ_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(120);
/// A commit runs the repository's hooks, which can run a test suite.
const COMMIT_TIMEOUT: Duration = Duration::from_secs(600);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(180);
/// Output kept from one git run.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// The diff a panel shows, at most.
pub const MAX_DIFF: usize = 512 * 1024;
/// Changed files listed, at most.
pub const MAX_FILES: usize = 500;
/// Commits listed for a pull request's default body, at most.
const MAX_COMMITS: usize = 30;
/// A commit message, at most.
const MAX_MESSAGE: usize = 16 * 1024;
/// A pull request body, at most.
const MAX_PR_BODY: usize = 64 * 1024;

/// One chat's worktree, as `<data>/chat-worktrees.json` keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWorktree {
    /// The worktree's top folder.
    pub path: PathBuf,
    /// The branch RMA made for it.
    pub branch: String,
    /// The commit it started from.
    pub base_sha: String,
    /// The branch the user's folder was on when the chat started, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    /// The repository's main worktree.
    pub repo: PathBuf,
    /// The folder the user picked: the chat goes back there when its
    /// worktree is removed.
    pub origin: PathBuf,
    pub created_at: i64,
}

// ---- Records ----

static RECORDS_LOCK: StdMutex<()> = StdMutex::new(());

fn records_path(data_dir: &Path) -> PathBuf {
    data_dir.join(RECORDS_FILE)
}

/// The records, or why they can't be read. A file that does not parse is an
/// error, never an empty list: saving over it would forget every other chat's
/// worktree.
fn load_records(data_dir: &Path) -> Result<BTreeMap<String, ChatWorktree>, String> {
    let path = records_path(data_dir);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            format!(
                "{} can't be read ({e}); it is left as it is",
                path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

fn save_records(data_dir: &Path, records: &BTreeMap<String, ChatWorktree>) -> Result<(), String> {
    let path = records_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(records).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, bytes).map_err(|e| format!("could not save chat worktrees: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("could not save chat worktrees: {e}"))
}

/// The worktree a chat started in, if RMA made one for it.
pub fn record(data_dir: &Path, chat: &SessionId) -> Option<ChatWorktree> {
    let _guard = RECORDS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_records(data_dir).ok()?.remove(&chat.to_string())
}

pub fn put_record(data_dir: &Path, chat: &SessionId, wt: ChatWorktree) -> Result<(), String> {
    let _guard = RECORDS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut records = load_records(data_dir)?;
    records.insert(chat.to_string(), wt);
    save_records(data_dir, &records)
}

pub(crate) fn drop_record(data_dir: &Path, chat: &SessionId) -> Result<(), String> {
    let _guard = RECORDS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut records = load_records(data_dir)?;
    if records.remove(&chat.to_string()).is_some() {
        save_records(data_dir, &records)?;
    }
    Ok(())
}

// ---- Running git ----

#[derive(Default)]
struct Run<'a> {
    stdin: Option<&'a str>,
    envs: Vec<(&'a str, std::ffi::OsString)>,
    timeout: Option<Duration>,
    /// Keep at most this much of stdout; the answer says when it was cut.
    max_out: Option<usize>,
}

struct Output {
    stdout: String,
    truncated: bool,
}

/// `git <args>` in `dir`. A non-zero exit is an error carrying git's own
/// words (stderr, or stdout when stderr says nothing).
async fn git<A: AsRef<OsStr>>(dir: &Path, args: &[A], run: Run<'_>) -> Result<Output, String> {
    let cmd = openremote_machine::git::command("git", dir, args);
    let mut cmd = tokio::process::Command::from(cmd);
    cmd.env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("LC_ALL", "C")
        .stdin(if run.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in &run.envs {
        cmd.env(key, value);
    }
    #[cfg(windows)]
    cmd.creation_flags(openremote_harness::creation_flags());
    let max_out = run.max_out.unwrap_or(MAX_OUTPUT);
    let deadline = run.timeout.unwrap_or(READ_TIMEOUT);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "git is not installed on this machine".to_string()
        } else {
            format!("could not run git: {e}")
        }
    })?;
    let mut stdout = child.stdout.take().ok_or("git gave no output")?;
    let mut stderr = child.stderr.take().ok_or("git gave no output")?;
    let stdin = child.stdin.take();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let work = async {
        if let (Some(text), Some(mut stdin)) = (run.stdin, stdin) {
            stdin
                .write_all(text.as_bytes())
                .await
                .map_err(|e| format!("could not write to git: {e}"))?;
            drop(stdin);
        }
        let read_out = async {
            let mut limited = (&mut stdout).take(max_out as u64 + 1);
            limited.read_to_end(&mut out).await?;
            // Drain the rest so git is never stuck on a full pipe.
            tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await?;
            Ok::<_, std::io::Error>(())
        };
        let read_err = async {
            let mut limited = (&mut stderr).take(64 * 1024);
            limited.read_to_end(&mut err).await?;
            tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await?;
            Ok::<_, std::io::Error>(())
        };
        let (a, b) = tokio::join!(read_out, read_err);
        a.and(b)
            .map_err(|e| format!("could not read git's output: {e}"))?;
        child
            .wait()
            .await
            .map_err(|e| format!("git did not finish: {e}"))
    };
    let status = match tokio::time::timeout(deadline, work).await {
        Ok(status) => status?,
        Err(_) => {
            // The whole tree: a hook git started (a test run, a signing
            // prompt) would otherwise outlive it and keep its index.lock.
            openremote_harness::kill_tree(&mut child).await;
            return Err(format!(
                "git took longer than {} s and was stopped",
                deadline.as_secs()
            ));
        }
    };
    if !status.success() {
        let stderr = String::from_utf8_lossy(&err);
        let stdout = String::from_utf8_lossy(&out);
        let detail = if stderr.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            stderr.trim().to_string()
        };
        return Err(if detail.is_empty() {
            format!("git exited with {status}")
        } else {
            detail
        });
    }
    let truncated = out.len() > max_out;
    if truncated {
        out.truncate(max_out);
    }
    Ok(Output {
        stdout: String::from_utf8_lossy(&out).into_owned(),
        truncated,
    })
}

pub(crate) async fn git_text<A: AsRef<OsStr>>(dir: &Path, args: &[A]) -> Result<String, String> {
    git(dir, args, Run::default()).await.map(|o| o.stdout)
}

/// `git add -A` at `top`, into `index` or the worktree's own, but a repository
/// inside this one is only recorded, never looked into.
async fn add_all(top: &Path, index: Option<&Path>) -> Result<(), String> {
    /// Every file of a large repository, on a line each.
    const MAX_LISTED: usize = 512 * 1024 * 1024;
    let run = || Run {
        envs: index
            .map(|index| ("GIT_INDEX_FILE", index.as_os_str().to_owned()))
            .into_iter()
            .collect(),
        timeout: Some(WRITE_TIMEOUT),
        max_out: Some(MAX_LISTED),
        ..Run::default()
    };
    let listed = git(top, Links::LIST, run()).await?;
    if listed.truncated {
        return Err("the repository has too many files".into());
    }
    for call in Links::read(top, &listed.stdout)?.add(&["-A"]) {
        git(top, &call, run()).await?;
    }
    Ok(())
}

/// One mutating git operation per repository at a time: a commit and a push
/// must not interleave, and chats in worktrees of one repository share its
/// object store and refs. Keyed by the repository's main worktree, so other
/// repositories never wait.
fn repo_gate(repo: &Path) -> Arc<tokio::sync::Mutex<()>> {
    type Gates = StdMutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>;
    static GATES: std::sync::OnceLock<Gates> = std::sync::OnceLock::new();
    let key = std::fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    GATES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key)
        .or_default()
        .clone()
}

// ---- Branch names ----

/// A branch name git accepts and no flag can hide in.
pub fn valid_branch(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    let bad = name.is_empty()
        || name.len() > 200
        || name.starts_with(['-', '/', '.'])
        || name.ends_with(['/', '.'])
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name == "@"
        || name.to_ascii_lowercase().ends_with(".lock")
        || !name.bytes().all(
            |b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' | b'/'),
        )
        || name
            .split('/')
            .any(|seg| seg.starts_with('.') || seg.to_ascii_lowercase().ends_with(".lock"));
    if bad {
        Err(format!("\"{raw}\" is not a branch name git accepts"))
    } else {
        Ok(name.to_string())
    }
}

// ---- Creating a chat's worktree ----

/// What `create_worktree` made: the record to keep, the folder the chat
/// starts in, and what the chat should be told.
pub struct Created {
    pub record: ChatWorktree,
    pub start: PathBuf,
    pub notes: Vec<String>,
}

/// A name for a chat's branch that no other chat has.
pub(crate) fn chat_branch() -> String {
    let short = uuid::Uuid::new_v4().simple().to_string();
    format!("{BRANCH_PREFIX}{}", &short[..8])
}

/// A new worktree of `repo`, the repository's main folder, at the commit `at`,
/// and the branch made for it: `wanted` when no branch there has that name.
pub(crate) async fn add_worktree(
    data_dir: &Path,
    repo: &Path,
    at: &str,
    wanted: Option<&str>,
) -> Result<(PathBuf, String), String> {
    let own = chat_branch();
    let root = data_dir.join(WORKTREE_DIR);
    std::fs::create_dir_all(&root)
        .map_err(|e| format!("could not make {}: {e}", root.display()))?;
    let path = root.join(own.replace(BRANCH_PREFIX, "c-"));
    let path_text = path.to_string_lossy().into_owned();
    let gate = repo_gate(repo);
    let _gate = gate.lock().await;
    let free = match wanted {
        Some(name) => {
            let full = format!("refs/heads/{name}");
            let look = in_main(repo, &["show-ref", "--verify", "--quiet", &full]);
            git_text(repo, &look).await.is_err()
        }
        None => false,
    };
    let branch = wanted.filter(|_| free).map_or(own, str::to_string);
    git(
        repo,
        &in_main(repo, &["worktree", "add", "-b", &branch, &path_text, at]),
        Run {
            timeout: Some(WRITE_TIMEOUT),
            ..Run::default()
        },
    )
    .await
    .map_err(|e| format!("git could not make the worktree: {e}"))?;
    Ok((path, branch))
}

/// Make a new worktree on a new branch from the commit `folder` is at.
pub async fn create_worktree(data_dir: &Path, folder: &Path) -> Result<Created, String> {
    let place = crate::git_place::place(folder)
        .filter(|_| crate::git_place::root(folder).is_some())
        .ok_or_else(|| {
            format!(
                "{} is not in a git repository, so a chat there can't have a worktree of its own",
                folder.display()
            )
        })?;
    let base_sha = git_text(&place.root, &["rev-parse", "--verify", "HEAD"])
        .await
        .map_err(|_| {
            "this repository has no commit yet, so there is nothing to start a worktree from"
                .to_string()
        })?
        .trim()
        .to_string();
    let (path, branch) = add_worktree(data_dir, &place.main, &base_sha, None).await?;
    let commit = &base_sha[..base_sha.len().min(7)];
    let mut notes = vec![format!(
        "This chat works in its own worktree, on branch {branch} from commit {commit}. Your folder stays as it is."
    )];
    let inside = folder
        .strip_prefix(&place.root)
        .ok()
        .filter(|rel| !rel.as_os_str().is_empty());
    let start = match inside {
        Some(rel) if path.join(rel).is_dir() => path.join(rel),
        Some(rel) => {
            notes.push(format!(
                "{} is not in commit {commit}, so the chat starts at the top of its worktree.",
                rel.display()
            ));
            path.clone()
        }
        None => path.clone(),
    };
    if let Ok(status) = git_text(&place.root, &["status", "--porcelain"]).await {
        let changed = status.lines().filter(|l| !l.trim().is_empty()).count();
        if changed > 0 {
            notes.push(format!(
                "Your folder has {changed} uncommitted change(s). The worktree starts from commit {commit} without them."
            ));
        }
    }
    Ok(Created {
        record: ChatWorktree {
            path,
            branch,
            base_sha,
            base_branch: place.branch,
            repo: place.main,
            origin: folder.to_path_buf(),
            created_at: openremote_core::now_ms(),
        },
        start,
        notes,
    })
}

/// Take back a worktree that was made for a chat that then failed to start.
/// It is fresh and clean, so plain removal and `-d` both succeed; anything
/// that has changed it since is left alone.
pub async fn discard_worktree(wt: &ChatWorktree) {
    let gate = repo_gate(&wt.repo);
    let _gate = gate.lock().await;
    let path = wt.path.to_string_lossy().into_owned();
    if git(
        &wt.repo,
        &in_main(&wt.repo, &["worktree", "remove", &path]),
        Run {
            timeout: Some(WRITE_TIMEOUT),
            ..Run::default()
        },
    )
    .await
    .is_ok()
    {
        let branch = in_main(&wt.repo, &["branch", "-d", &wt.branch]);
        let _ = git_text(&wt.repo, &branch).await;
    }
}

// ---- Status ----

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct FileChange {
    pub path: String,
    /// The path before a rename or copy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// `added`, `modified`, `deleted`, `renamed`, `copied`, `untracked`,
    /// `conflicted` or `changed`.
    pub change: &'static str,
    /// Some of it is staged.
    pub staged: bool,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Porcelain {
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileChange>,
    pub files_total: usize,
}

fn change_word(x: u8, y: u8) -> &'static str {
    let pick = if x != b'.' { x } else { y };
    match pick {
        b'A' => "added",
        b'M' | b'T' => "modified",
        b'D' => "deleted",
        b'R' => "renamed",
        b'C' => "copied",
        _ => "changed",
    }
}

/// Parse `git status --porcelain=v2 --branch -z`.
pub fn parse_porcelain_v2(raw: &str) -> Porcelain {
    let mut out = Porcelain::default();
    let mut fields = raw.split('\0').peekable();
    while let Some(entry) = fields.next() {
        if entry.is_empty() {
            continue;
        }
        if let Some(header) = entry.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" if value != "(initial)" => out.oid = Some(value.to_string()),
                "branch.head" if value != "(detached)" => out.branch = Some(value.to_string()),
                "branch.upstream" => out.upstream = Some(value.to_string()),
                "branch.ab" => {
                    for part in value.split(' ') {
                        if let Some(n) = part.strip_prefix('+') {
                            out.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            out.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let file = match entry.as_bytes()[0] {
            b'1' => {
                let parts: Vec<&str> = entry.splitn(9, ' ').collect();
                (parts.len() == 9).then(|| {
                    let xy = parts[1].as_bytes();
                    FileChange {
                        path: parts[8].to_string(),
                        from: None,
                        change: change_word(xy[0], xy[1]),
                        staged: xy[0] != b'.',
                    }
                })
            }
            b'2' => {
                let parts: Vec<&str> = entry.splitn(10, ' ').collect();
                let from = fields.next().map(str::to_string);
                (parts.len() == 10).then(|| {
                    let xy = parts[1].as_bytes();
                    FileChange {
                        path: parts[9].to_string(),
                        from,
                        change: change_word(xy[0], xy[1]),
                        staged: xy[0] != b'.',
                    }
                })
            }
            b'u' => entry.splitn(11, ' ').nth(10).map(|path| FileChange {
                path: path.to_string(),
                from: None,
                change: "conflicted",
                staged: false,
            }),
            b'?' => entry.get(2..).map(|path| FileChange {
                path: path.to_string(),
                from: None,
                change: "untracked",
                staged: false,
            }),
            _ => None,
        };
        if let Some(file) = file {
            out.files_total += 1;
            if out.files.len() < MAX_FILES {
                out.files.push(file);
            }
        }
    }
    out
}

/// The folder a chat works in, on this machine.
fn chat_folder(session: &Session) -> Result<PathBuf, (StatusCode, String)> {
    let folder = session.workspace.clone().ok_or((
        StatusCode::CONFLICT,
        "this chat has no project folder, so it has no git repository".to_string(),
    ))?;
    if !folder.is_dir() {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "{} is not a folder on this machine any more",
                folder.display()
            ),
        ));
    }
    Ok(folder)
}

fn is_busy(session: &Session) -> bool {
    matches!(
        session.status,
        SessionStatus::Working | SessionStatus::Waiting | SessionStatus::Starting
    )
}

const BUSY: &str = "a turn is running in this chat - wait for it to finish, or stop it, first";

fn json_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

/// The chat, when it runs on this machine; otherwise the answer to send.
fn find_chat(app: &App, id: &str) -> Result<Session, Box<Response>> {
    let id = SessionId::parse(id)
        .ok_or_else(|| Box::new(json_error(StatusCode::BAD_REQUEST, "bad chat id")))?;
    let session = app
        .supervisor
        .session(&id)
        .map_err(|_| Box::new(json_error(StatusCode::NOT_FOUND, "no such chat")))?;
    let here = crate::supervisor::lock_recovering(&app.store).executes_here(&session);
    if !here {
        return Err(Box::new(json_error(
            StatusCode::CONFLICT,
            "this chat runs on another device - its git lives there",
        )));
    }
    Ok(session)
}

/// The remote a branch pushes to: its upstream's, else `origin`, else the
/// only one there is.
async fn push_remote(top: &Path, branch: &str) -> Option<String> {
    let key = format!("branch.{branch}.remote");
    if let Ok(name) = git_text(top, &["config", "--get", &key]).await {
        let name = name.trim();
        if !name.is_empty() && name != "." {
            return Some(name.to_string());
        }
    }
    let remotes = git_text(top, &["remote"]).await.ok()?;
    let names: Vec<&str> = remotes
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if names.contains(&"origin") {
        Some("origin".into())
    } else if names.len() == 1 {
        Some(names[0].to_string())
    } else {
        None
    }
}

/// A remote URL with any user name or token taken out.
pub fn safe_url(url: &str) -> String {
    let url = url.trim();
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((auth, host)) if !auth.contains('/') => format!("{scheme}://{host}"),
            _ => url.to_string(),
        },
        None => url.to_string(),
    }
}

pub fn is_github(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("github.com/") || lower.contains("github.com:")
}

/// `owner/name` of a remote on github.com.
fn github_name(url: &str) -> Option<String> {
    const HOST: &str = "github.com";
    let url = safe_url(url);
    let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    let rest = rest.strip_prefix("git@").unwrap_or(rest);
    let host = rest.get(..HOST.len())?;
    let path = rest[HOST.len()..].strip_prefix(['/', ':'])?;
    let path = path.trim_end_matches('/');
    let name = path.strip_suffix(".git").unwrap_or(path);
    let known = host.eq_ignore_ascii_case(HOST) && openremote_bots::is_repository(name);
    known.then(|| name.to_string())
}

/// The GitHub repositories these folders are copies of, in their order.
pub(crate) async fn github_repositories(folders: Vec<PathBuf>) -> Vec<String> {
    use futures_util::StreamExt as _;
    const MOST_FOLDERS: usize = 60;
    const AT_ONCE: usize = 8;
    let remotes = futures_util::stream::iter(folders.into_iter().take(MOST_FOLDERS))
        .map(|folder| async move { git_text(&folder, &["remote", "-v"]).await })
        .buffered(AT_ONCE)
        .collect::<Vec<_>>()
        .await;
    let mut names: Vec<String> = Vec::new();
    // A folder that is no repository has none.
    for line in remotes.iter().flatten().flat_map(|said| said.lines()) {
        let url = line.split_whitespace().nth(1);
        let Some(name) = url.and_then(github_name) else {
            continue;
        };
        if !names.iter().any(|known| known.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    names
}

#[derive(Serialize)]
struct Commit {
    sha: String,
    subject: String,
}

/// What a pull request from this branch would be measured against: the
/// remote's default branch when git knows it, else the commit the chat's
/// worktree started from, else the branch's upstream. Never "what is not
/// pushed yet": right after a push that is nothing, and the pull request a
/// reviewer wants next would look empty.
async fn pr_base(top: &Path, remote: Option<&str>, worktree_base: Option<&str>) -> Option<String> {
    if let Some(remote) = remote {
        let head = format!("refs/remotes/{remote}/HEAD");
        if let Ok(target) = git_text(top, &["symbolic-ref", "--quiet", &head]).await {
            let target = target.trim();
            if target.starts_with("refs/remotes/") {
                return Some(target.to_string());
            }
        }
    }
    if let Some(base) = worktree_base {
        return Some(base.to_string());
    }
    git_text(top, &["rev-parse", "--verify", "--quiet", "@{upstream}"])
        .await
        .ok()
        .map(|_| "@{upstream}".to_string())
}

/// The commits this branch has that `base` does not, newest first.
async fn commits_since(top: &Path, base: Option<&str>) -> Vec<Commit> {
    let Some(base) = base else {
        return Vec::new();
    };
    let range = format!("{base}..HEAD");
    let limit = format!("-{MAX_COMMITS}");
    let Ok(log) = git_text(top, &["log", &limit, "--format=%h%x1f%s", &range, "--"]).await else {
        return Vec::new();
    };
    log.lines()
        .filter_map(|line| {
            let (sha, subject) = line.split_once('\u{1f}')?;
            Some(Commit {
                sha: sha.to_string(),
                subject: subject.to_string(),
            })
        })
        .collect()
}

async fn status_value(app: &App, session: &Session) -> Result<Value, (StatusCode, String)> {
    let folder = chat_folder(session)?;
    let Some(place) = crate::git_place::place(&folder) else {
        return Ok(json!({
            "repository": false,
            "folder": folder,
            "reason": "this chat's folder is not in a git repository",
        }));
    };
    let top = place.root.clone();
    let raw = git_text(
        &top,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
        ],
    )
    .await
    .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    let status = parse_porcelain_v2(&raw);
    let record = record(&app.data_dir, &session.id);
    let worktree = record.as_ref().filter(|wt| folder.starts_with(&wt.path));
    let remote_name = match &status.branch {
        Some(branch) => push_remote(&top, branch).await,
        None => None,
    };
    let remote = match &remote_name {
        Some(name) => git_text(&top, &["remote", "get-url", name])
            .await
            .ok()
            .map(|url| {
                let url = safe_url(&url);
                json!({"name": name, "url": url, "github": is_github(&url)})
            }),
        None => None,
    };
    let last = git_text(&top, &["log", "-1", "--format=%h%x1f%s"])
        .await
        .ok()
        .and_then(|line| {
            let (sha, subject) = line.trim_end().split_once('\u{1f}')?;
            Some(json!({"sha": sha, "subject": subject}))
        });
    let base = pr_base(
        &top,
        remote_name.as_deref(),
        worktree.map(|wt| wt.base_sha.as_str()),
    )
    .await;
    let ahead = commits_since(&top, base.as_deref()).await;
    Ok(json!({
        "repository": true,
        "folder": folder,
        "root": top,
        "branch": status.branch,
        "detached": place.detached,
        "upstream": status.upstream,
        "ahead": status.ahead,
        "behind": status.behind,
        "files": status.files,
        "files_total": status.files_total,
        "files_truncated": status.files_total > status.files.len(),
        "remote": remote,
        "last_commit": last,
        "commits": ahead,
        "pr_base": base,
        "worktree": worktree.map(|wt| json!({
            "path": wt.path,
            "branch": wt.branch,
            "base": wt.base_sha,
            "base_branch": wt.base_branch,
            "origin": wt.origin,
        })),
        "busy": is_busy(session),
    }))
}

/// `GET /sessions/{id}/git`
async fn get_status(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let session = match find_chat(&app, &id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    match status_value(&app, &session).await {
        Ok(v) => Json(v).into_response(),
        Err((code, msg)) => json_error(code, &msg),
    }
}

// ---- Diff ----

/// A copy of the folder's index, to change and throw away. It keeps the
/// index's time: Git reads a file again when it was written in the same second
/// as the index, and with a newer index it would miss a change of equal length.
async fn scratch_index(data_dir: &Path, top: &Path) -> Result<PathBuf, String> {
    let index = git_text(
        top,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )
    .await
    .map(|p| PathBuf::from(p.trim()))
    .ok();
    let tmp_dir = data_dir.join("tmp");
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("could not make a scratch folder: {e}"))?;
    let tmp = tmp_dir.join(format!("diff-index-{}", uuid::Uuid::new_v4().simple()));
    if let Some(index) = index.filter(|p| p.is_file()) {
        copy_with_time(&index, &tmp).map_err(|e| format!("could not copy the index: {e}"))?;
    }
    Ok(tmp)
}

fn copy_with_time(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut from = std::fs::File::open(from)?;
    let at = from.metadata()?.modified()?;
    let mut to = std::fs::File::create(to)?;
    std::io::copy(&mut from, &mut to)?;
    to.set_modified(at)
}

/// The folder as the next commit would have it with every change in it,
/// untracked files too: a tree in the repository, which no name leads to. What
/// the user staged is not touched.
pub(crate) async fn tree_of(data_dir: &Path, top: &Path) -> Result<String, String> {
    let tmp = scratch_index(data_dir, top).await?;
    let result = async {
        add_all(top, Some(&tmp)).await?;
        let run = Run {
            envs: vec![("GIT_INDEX_FILE", tmp.clone().into_os_string())],
            timeout: Some(WRITE_TIMEOUT),
            ..Run::default()
        };
        let tree = git(top, &["write-tree"], run).await?;
        Ok(tree.stdout.trim().to_string())
    }
    .await;
    let _ = std::fs::remove_file(&tmp);
    result
}

/// The real diff of a folder's working tree against `HEAD`, untracked files
/// included. It goes through a copy of the index, so what the user staged is
/// never touched.
pub async fn working_diff(data_dir: &Path, top: &Path) -> Result<(String, bool), String> {
    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let against = match git_text(top, &["rev-parse", "--verify", "-q", "HEAD"]).await {
        Ok(sha) if !sha.trim().is_empty() => sha.trim().to_string(),
        _ => EMPTY_TREE.to_string(),
    };
    let tmp = scratch_index(data_dir, top).await?;
    let env = || vec![("GIT_INDEX_FILE", tmp.clone().into_os_string())];
    let result = async {
        add_all(top, Some(&tmp)).await?;
        let out = git(
            top,
            &[
                "diff",
                "--cached",
                "--no-color",
                "--no-ext-diff",
                "-M",
                &against,
                "--",
            ],
            Run {
                envs: env(),
                timeout: Some(WRITE_TIMEOUT),
                max_out: Some(MAX_DIFF),
                ..Run::default()
            },
        )
        .await?;
        Ok::<_, String>((out.stdout, out.truncated))
    }
    .await;
    let _ = std::fs::remove_file(&tmp);
    result
}

/// `GET /sessions/{id}/git/diff`
async fn get_diff(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let session = match find_chat(&app, &id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let folder = match chat_folder(&session) {
        Ok(f) => f,
        Err((code, msg)) => return json_error(code, &msg),
    };
    let Some(place) = crate::git_place::place(&folder) else {
        return json_error(
            StatusCode::CONFLICT,
            "this chat's folder is not in a git repository",
        );
    };
    match working_diff(&app.data_dir, &place.root).await {
        Ok((diff, truncated)) => {
            Json(json!({"diff": diff, "truncated": truncated})).into_response()
        }
        Err(e) => json_error(StatusCode::BAD_GATEWAY, &e),
    }
}

#[derive(Deserialize)]
struct FolderDiffQuery {
    cwd: String,
    /// Only count the changed files, without reading what changed in them.
    #[serde(default)]
    stat: bool,
}

/// `GET /git/diff?cwd=<folder>` - the diff of a project folder before any chat
/// works in it. With `stat=true`, `{"files": n}` alone.
async fn get_folder_diff(
    State(app): State<Arc<App>>,
    Query(query): Query<FolderDiffQuery>,
) -> Response {
    let folder = PathBuf::from(&query.cwd);
    if !folder.is_absolute() || !folder.is_dir() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "cwd must point to an existing directory",
        );
    }
    let Some(top) = crate::git_place::root(&folder) else {
        return json_error(
            StatusCode::CONFLICT,
            "this folder is not in a git repository",
        );
    };
    let answer = if query.stat {
        changed_files(&top)
            .await
            .map(|files| json!({"files": files}))
    } else {
        working_diff(&app.data_dir, &top)
            .await
            .map(|(diff, truncated)| json!({"diff": diff, "truncated": truncated}))
    };
    match answer {
        Ok(value) => Json(value).into_response(),
        Err(e) => json_error(StatusCode::BAD_GATEWAY, &e),
    }
}

/// How many files of a repository differ from `HEAD`, untracked ones included.
async fn changed_files(top: &Path) -> Result<usize, String> {
    let raw = git_text(
        top,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
        ],
    )
    .await?;
    Ok(parse_porcelain_v2(&raw).files_total)
}

// ---- Commit ----

#[derive(Deserialize)]
struct CommitBody {
    message: String,
}

/// The first chat other than `except` that has a turn running in a folder
/// under `top`: a commit there would take its half-written files.
fn busy_under(app: &App, top: &Path, except: Option<&SessionId>) -> Option<Session> {
    app.supervisor.sessions().into_iter().find(|s| {
        Some(&s.id) != except
            && is_busy(s)
            && s.workspace.as_ref().is_some_and(|w| w.starts_with(top))
    })
}

const BUSY_HERE: &str =
    "a turn is running in a chat in this repository - wait for it to finish, or stop it, first";

/// `POST /sessions/{id}/git/commit` - stage every change and commit it.
async fn post_commit(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<CommitBody>,
) -> Response {
    let session = match find_chat(&app, &id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if is_busy(&session) {
        return json_error(StatusCode::CONFLICT, BUSY);
    }
    let message = body.message.trim();
    if message.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "write a commit message");
    }
    if message.len() > MAX_MESSAGE {
        return json_error(StatusCode::BAD_REQUEST, "the commit message is too long");
    }
    let folder = match chat_folder(&session) {
        Ok(f) => f,
        Err((code, msg)) => return json_error(code, &msg),
    };
    let Some(place) = crate::git_place::place(&folder) else {
        return json_error(
            StatusCode::CONFLICT,
            "this chat's folder is not in a git repository",
        );
    };
    let top = place.root;
    if busy_under(&app, &top, None).is_some() {
        return json_error(StatusCode::CONFLICT, BUSY_HERE);
    }
    let gate = repo_gate(&place.main);
    let _gate = gate.lock().await;
    // A turn can open while this waited behind another write.
    if busy_under(&app, &top, None).is_some() {
        return json_error(StatusCode::CONFLICT, BUSY_HERE);
    }
    if let Err(e) = add_all(&top, None).await {
        return json_error(StatusCode::BAD_GATEWAY, &e);
    }
    let staged = git_text(&top, &["diff", "--cached", "--name-only", "-z"]).await;
    if matches!(&staged, Ok(names) if names.trim_matches('\0').is_empty()) {
        return json_error(StatusCode::CONFLICT, "there is nothing to commit");
    }
    let committed = git(
        &top,
        &["commit", "-F", "-"],
        Run {
            stdin: Some(message),
            timeout: Some(COMMIT_TIMEOUT),
            ..Run::default()
        },
    )
    .await;
    if let Err(e) = committed {
        return json_error(StatusCode::CONFLICT, &format!("git did not commit: {e}"));
    }
    let head = git_text(&top, &["log", "-1", "--format=%h%x1f%s"])
        .await
        .unwrap_or_default();
    let (sha, subject) = head.trim_end().split_once('\u{1f}').unwrap_or(("", ""));
    Json(json!({"sha": sha, "subject": subject})).into_response()
}

// ---- Push ----

/// What a push names: the remote, and a refspec with no `+`. Its upstream's
/// when the branch has one, else `refs/heads/<branch>` on the push remote
/// with `-u`. Naming both keeps the user's push configuration (a matching
/// push, a forcing refspec) out of it.
pub fn push_refspec(branch: &str, upstream_ref: Option<&str>) -> Result<String, String> {
    if branch.is_empty() || branch.contains(':') || branch.starts_with('-') {
        return Err(format!("\"{branch}\" can't be pushed by name"));
    }
    let dst = match upstream_ref.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) if r.starts_with("refs/heads/") && !r.contains(':') => r.to_string(),
        Some(r) => return Err(format!("the upstream {r} is not a branch")),
        None => format!("refs/heads/{branch}"),
    };
    Ok(format!("refs/heads/{branch}:{dst}"))
}

async fn push(top: &Path) -> Result<Value, (StatusCode, String)> {
    let branch = git_text(top, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .map(|b| b.trim().to_string())
        .map_err(|_| {
            (
                StatusCode::CONFLICT,
                "this folder is not on a branch (detached HEAD) - nothing to push".to_string(),
            )
        })?;
    let upstream_remote = git_text(
        top,
        &["config", "--get", &format!("branch.{branch}.remote")],
    )
    .await
    .ok()
    .map(|r| r.trim().to_string())
    .filter(|r| !r.is_empty() && r != ".");
    let upstream_ref = git_text(top, &["config", "--get", &format!("branch.{branch}.merge")])
        .await
        .ok()
        .map(|r| r.trim().to_string());
    let (remote, set_upstream, dst) = match (upstream_remote, upstream_ref) {
        (Some(remote), Some(merge)) => (remote, false, Some(merge)),
        _ => (
            push_remote(top, &branch).await.ok_or((
                StatusCode::CONFLICT,
                "this repository has no remote to push to".to_string(),
            ))?,
            true,
            None,
        ),
    };
    if remote.starts_with('-') {
        return Err((
            StatusCode::CONFLICT,
            format!("\"{remote}\" is not a remote name"),
        ));
    }
    let refspec = push_refspec(&branch, dst.as_deref()).map_err(|e| (StatusCode::CONFLICT, e))?;
    let mut args = vec!["push", "--porcelain"];
    if set_upstream {
        args.push("-u");
    }
    args.push(&remote);
    args.push(&refspec);
    git(
        top,
        &args,
        Run {
            timeout: Some(NETWORK_TIMEOUT),
            ..Run::default()
        },
    )
    .await
    .map_err(|e| (StatusCode::BAD_GATEWAY, format!("git did not push: {e}")))?;
    Ok(json!({"pushed": true, "remote": remote, "branch": branch}))
}

/// `POST /sessions/{id}/git/push` - push the chat's branch, setting its
/// upstream the first time. Never forces.
async fn post_push(State(app): State<Arc<App>>, AxumPath(id): AxumPath<String>) -> Response {
    let session = match find_chat(&app, &id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let folder = match chat_folder(&session) {
        Ok(f) => f,
        Err((code, msg)) => return json_error(code, &msg),
    };
    let Some(place) = crate::git_place::place(&folder) else {
        return json_error(
            StatusCode::CONFLICT,
            "this chat's folder is not in a git repository",
        );
    };
    let gate = repo_gate(&place.main);
    let _gate = gate.lock().await;
    match push(&place.root).await {
        Ok(v) => Json(v).into_response(),
        Err((code, msg)) => json_error(code, &msg),
    }
}

// ---- Pull request ----

#[derive(Deserialize)]
struct PrBody {
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    base: Option<String>,
}

/// `POST /sessions/{id}/git/pr` - push when needed, then open a GitHub pull
/// request with the user's own `gh` sign-in.
async fn post_pr(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<PrBody>,
) -> Response {
    let session = match find_chat(&app, &id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    if body.body.len() > MAX_PR_BODY {
        return json_error(
            StatusCode::BAD_REQUEST,
            "the pull request description is too long",
        );
    }
    let base = match body
        .base
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
    {
        Some(b) => match valid_branch(b) {
            Ok(b) => Some(b),
            Err(e) => return json_error(StatusCode::BAD_REQUEST, &e),
        },
        None => None,
    };
    let folder = match chat_folder(&session) {
        Ok(f) => f,
        Err((code, msg)) => return json_error(code, &msg),
    };
    let Some(place) = crate::git_place::place(&folder) else {
        return json_error(
            StatusCode::CONFLICT,
            "this chat's folder is not in a git repository",
        );
    };
    let top = place.root;
    {
        // Only the push takes the repository's turn; gh talks to GitHub
        // after it, without holding up other writes.
        let gate = repo_gate(&place.main);
        let _gate = gate.lock().await;
        let raw = git_text(
            &top,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
            ],
        )
        .await
        .unwrap_or_default();
        let status = parse_porcelain_v2(&raw);
        if status.upstream.is_none() || status.ahead > 0 {
            if let Err((code, msg)) = push(&top).await {
                return json_error(code, &msg);
            }
        }
    }
    match app
        .github
        .client
        .create_pr_with_stdin_body(
            None,
            Some(&top),
            &body.title,
            &body.body,
            base.as_deref(),
            body.draft,
        )
        .await
    {
        Ok(out) => {
            let url = out
                .lines()
                .rev()
                .find(|l| l.trim_start().starts_with("https://"))
                .unwrap_or(out.trim())
                .trim()
                .to_string();
            Json(json!({"url": url, "draft": body.draft})).into_response()
        }
        Err(err) => {
            let code = match err {
                crate::github::GithubError::InvalidInput(_) => StatusCode::BAD_REQUEST,
                crate::github::GithubError::GhNotInstalled => StatusCode::CONFLICT,
                _ => StatusCode::BAD_GATEWAY,
            };
            json_error(code, &err.to_string())
        }
    }
}

// ---- Removing a chat's worktree ----

#[derive(Deserialize, Default)]
struct RemoveBody {
    /// Remove even though git ignores files in the worktree (a build folder,
    /// a local `.env`): they go with it. The first answer lists them.
    #[serde(default)]
    discard_ignored: bool,
}

/// One path as git and Windows may each spell it: slashes one way, no
/// verbatim prefix, no trailing slash, and case folded on Windows.
fn path_key(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    if cfg!(windows) {
        s = s.to_lowercase();
    }
    s
}

/// Whether git still lists `path` as one of the repository's worktrees.
async fn registered(repo: &Path, path: &Path) -> Result<bool, String> {
    let list = in_main(repo, &["worktree", "list", "--porcelain"]);
    let list = git_text(repo, &list).await?;
    let want = path_key(&path.to_string_lossy());
    let canon = std::fs::canonicalize(path)
        .ok()
        .map(|p| path_key(&p.to_string_lossy()));
    Ok(list
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .any(|p| {
            let got = path_key(p);
            got == want || canon.as_deref() == Some(got.as_str())
        }))
}

/// What git is in the middle of in `wt`, if anything.
pub(crate) async fn in_progress(wt: &Path) -> Result<Option<&'static str>, String> {
    let git_dir = git_text(wt, &["rev-parse", "--absolute-git-dir"]).await?;
    let git_dir = PathBuf::from(git_dir.trim());
    let begun = [
        ("rebase-merge", "a rebase"),
        ("rebase-apply", "a rebase"),
        ("MERGE_HEAD", "a merge"),
        ("CHERRY_PICK_HEAD", "a cherry-pick"),
        ("REVERT_HEAD", "a revert"),
        ("BISECT_LOG", "a bisect"),
    ];
    let begun = begun
        .into_iter()
        .find(|(file, _)| git_dir.join(file).exists());
    Ok(begun.map(|(_, what)| what))
}

/// Why the worktree can't go yet without losing something, if anything.
async fn removal_blocker(wt: &Path, discard_ignored: bool) -> Result<Option<Value>, String> {
    let status = git_text(wt, &["--no-optional-locks", "status", "--porcelain"]).await?;
    let changed = status.lines().filter(|l| !l.trim().is_empty()).count();
    if changed > 0 {
        return Ok(Some(json!({
            "code": "uncommitted",
            "error": format!("the worktree has {changed} uncommitted change(s) - commit them, or discard them, first"),
        })));
    }
    // The status above says nothing of what changed inside these.
    let links = Links::read(wt, &git_text(wt, Links::LIST).await?)?;
    let inside = links.filled(wt);
    if !inside.is_empty() {
        return Ok(Some(json!({
            "code": "repositories",
            "error": format!(
                "the worktree has other git repositories inside it ({}), and they may hold unsaved work - save what you need there, then remove the worktree yourself with git worktree remove --force \"{}\"",
                inside.iter().take(5).copied().collect::<Vec<_>>().join(", "),
                wt.display()
            ),
        })));
    }
    if let Some(what) = in_progress(wt).await? {
        return Ok(Some(json!({
            "code": "in-progress",
            "error": format!("{what} is in progress in the worktree - finish or abort it first"),
        })));
    }
    if git_text(wt, &["symbolic-ref", "--quiet", "HEAD"])
        .await
        .is_err()
    {
        // Detached: its commits survive only if some ref holds them.
        let holders = git_text(
            wt,
            &[
                "for-each-ref",
                "--count=1",
                "--contains",
                "HEAD",
                "--format=%(refname)",
            ],
        )
        .await
        .unwrap_or_default();
        if holders.trim().is_empty() {
            return Ok(Some(json!({
                "code": "detached",
                "error": "the worktree is on a detached HEAD with commits no branch holds - put them on a branch first",
            })));
        }
    }
    if !discard_ignored {
        let raw = git_text(
            wt,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--ignored",
                "-z",
            ],
        )
        .await?;
        let ignored: Vec<&str> = raw
            .split('\0')
            .filter_map(|e| e.strip_prefix("!! "))
            .collect();
        if !ignored.is_empty() {
            return Ok(Some(json!({
                "code": "ignored-files",
                "error": format!(
                    "git ignores {} file(s) or folder(s) in the worktree, and they would go with it",
                    ignored.len()
                ),
                "ignored": ignored.iter().take(20).collect::<Vec<_>>(),
                "ignored_total": ignored.len(),
            })));
        }
    }
    Ok(None)
}

/// `POST /sessions/{id}/git/worktree/remove` - finish a worktree chat: move
/// it back to the folder it came from, remove the worktree when nothing in it
/// would be lost, and delete its branch only when that branch is merged.
async fn post_remove_worktree(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<RemoveBody>,
) -> Response {
    let session = match find_chat(&app, &id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let Some(wt) = record(&app.data_dir, &session.id) else {
        return json_error(StatusCode::NOT_FOUND, "this chat has no worktree of RMA's");
    };
    if is_busy(&session) {
        return json_error(StatusCode::CONFLICT, BUSY);
    }
    if let Some(other) = app.supervisor.sessions().into_iter().find(|s| {
        s.id != session.id
            && s.status.is_alive()
            && s.workspace
                .as_ref()
                .is_some_and(|w| w.starts_with(&wt.path))
    }) {
        let name = other.title.unwrap_or_else(|| "another chat".to_string());
        return json_error(
            StatusCode::CONFLICT,
            &format!("{name} is running in this worktree - stop it or move it first"),
        );
    }
    let listed = match registered(&wt.repo, &wt.path).await {
        Ok(listed) => listed,
        Err(e) => return json_error(StatusCode::BAD_GATEWAY, &e),
    };
    let live = listed && wt.path.is_dir();
    if live {
        match removal_blocker(&wt.path, body.discard_ignored).await {
            Ok(None) => {}
            Ok(Some(refusal)) => {
                return (StatusCode::CONFLICT, Json(refusal)).into_response();
            }
            Err(e) => return json_error(StatusCode::BAD_GATEWAY, &e),
        }
    }
    // The chat leaves the worktree before it goes: its App must not be
    // running in a folder that is about to disappear.
    let in_worktree = session
        .workspace
        .as_ref()
        .is_some_and(|w| w.starts_with(&wt.path));
    if in_worktree {
        let target = wt.origin.is_dir().then(|| wt.origin.clone());
        if let Err(err) = app
            .supervisor
            .move_chat_to_folder(&session.id, target)
            .await
        {
            return json_error(StatusCode::CONFLICT, &err.to_string());
        }
    }
    let gate = repo_gate(&wt.repo);
    let _gate = gate.lock().await;
    let mut leftover = None;
    if live {
        let path = wt.path.to_string_lossy().into_owned();
        // An App that just stopped can hold the folder for a moment.
        let mut last = Ok(());
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
            last = git(
                &wt.repo,
                &in_main(&wt.repo, &["worktree", "remove", &path]),
                Run {
                    timeout: Some(WRITE_TIMEOUT),
                    ..Run::default()
                },
            )
            .await
            .map(|_| ());
            if last.is_ok() || !wt.path.is_dir() {
                break;
            }
        }
        if let Err(e) = last {
            // Windows: git can unregister the worktree and delete most of it,
            // then stop at a file another program holds. That worktree is
            // gone as far as git knows; only a folder is left.
            match registered(&wt.repo, &wt.path).await {
                Ok(false) => leftover = Some(wt.path.clone()),
                _ => {
                    return json_error(
                        StatusCode::CONFLICT,
                        &format!("the chat moved back, but git kept the worktree: {e}"),
                    );
                }
            }
        }
    } else if wt.path.is_dir() {
        leftover = Some(wt.path.clone());
    }
    // The branch goes only when the checkout the chat came from already has
    // every commit on it. `git branch -d` alone would also take a branch that
    // is merged only into its own upstream, leaving its work on the remote
    // and nowhere on this machine.
    let merged = git_text(
        &wt.repo,
        &in_main(
            &wt.repo,
            &["merge-base", "--is-ancestor", &wt.branch, "HEAD"],
        ),
    )
    .await
    .is_ok();
    let deleted = merged
        && git_text(&wt.repo, &in_main(&wt.repo, &["branch", "-d", &wt.branch]))
            .await
            .is_ok();
    let branch_kept = (!deleted).then(|| {
        format!(
            "Branch {} is kept: it has commits that are not merged.",
            wt.branch
        )
    });
    if let Err(e) = drop_record(&app.data_dir, &session.id) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    let mut note = match &branch_kept {
        Some(kept) => format!("The worktree is removed. {kept}"),
        None => format!("The worktree is removed, and branch {} with it.", wt.branch),
    };
    if let Some(left) = &leftover {
        note.push_str(&format!(
            " Some files were in use, so {} is still on disk: delete it when nothing uses it.",
            left.display()
        ));
    }
    let _ = app.supervisor.append_note(&session.id, note.clone());
    Json(json!({
        "removed": true,
        "branch": wt.branch,
        "branch_kept": branch_kept.is_some(),
        "leftover": leftover,
        "note": note,
    }))
    .into_response()
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/git/diff", get(get_folder_diff))
        .route("/sessions/{id}/git", get(get_status))
        .route("/sessions/{id}/git/diff", get(get_diff))
        .route("/sessions/{id}/git/commit", post(post_commit))
        .route("/sessions/{id}/git/push", post(post_push))
        .route("/sessions/{id}/git/pr", post(post_pr))
        .route(
            "/sessions/{id}/git/worktree/remove",
            post(post_remove_worktree),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_on_github_names_its_repository() {
        for url in [
            "https://github.com/acme/app.git",
            "https://me:token@github.com/acme/app",
            "git@github.com:acme/app.git",
            "ssh://git@github.com/acme/app.git",
            "https://GitHub.com/acme/app/",
        ] {
            assert_eq!(github_name(url).as_deref(), Some("acme/app"), "{url}");
        }
        for url in [
            "https://gitlab.com/acme/app.git",
            "https://github.com.evil.example/acme/app",
            "https://github.com/acme",
            "../app",
            "",
        ] {
            assert_eq!(github_name(url), None, "{url}");
        }
    }

    #[test]
    fn porcelain_v2_reads_the_branch_line_and_every_kind_of_file() {
        let raw = [
            "# branch.oid 1111111111111111111111111111111111111111",
            "# branch.head feature/x",
            "# branch.upstream origin/feature/x",
            "# branch.ab +2 -1",
            "1 .M N... 100644 100644 100644 aaa bbb src/main.rs",
            "1 A. N... 000000 100644 100644 000 ccc new file.txt",
            "2 R. N... 100644 100644 100644 ddd eee R100 lib/new.rs",
            "lib/old.rs",
            "u UU N... 100644 100644 100644 100644 f1 f2 f3 both.txt",
            "? notes/todo.md",
            "",
        ]
        .join("\0");
        let p = parse_porcelain_v2(&raw);
        assert_eq!(p.branch.as_deref(), Some("feature/x"));
        assert_eq!(p.upstream.as_deref(), Some("origin/feature/x"));
        assert_eq!((p.ahead, p.behind), (2, 1));
        assert_eq!(p.files_total, 5);
        let words: Vec<_> = p
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change, f.staged))
            .collect();
        assert_eq!(
            words,
            vec![
                ("src/main.rs", "modified", false),
                ("new file.txt", "added", true),
                ("lib/new.rs", "renamed", true),
                ("both.txt", "conflicted", false),
                ("notes/todo.md", "untracked", false),
            ]
        );
        assert_eq!(p.files[2].from.as_deref(), Some("lib/old.rs"));
    }

    #[test]
    fn a_detached_head_and_a_fresh_repository_have_no_branch_or_commit() {
        let raw = "# branch.oid (initial)\0# branch.head (detached)\0";
        let p = parse_porcelain_v2(raw);
        assert_eq!(p.branch, None);
        assert_eq!(p.oid, None);
        assert!(p.files.is_empty());
    }

    #[test]
    fn a_long_status_lists_at_most_max_files_but_counts_them_all() {
        let raw: String = (0..MAX_FILES + 7).map(|i| format!("? f{i}\0")).collect();
        let p = parse_porcelain_v2(&raw);
        assert_eq!(p.files.len(), MAX_FILES);
        assert_eq!(p.files_total, MAX_FILES + 7);
    }

    #[test]
    fn branch_names_that_could_be_flags_or_ranges_are_refused() {
        for bad in [
            "", "-f", "--force", "a..b", "a b", "x.lock", "/a", "a/", "@", "a@{1}", ".hidden",
            "a/.b",
        ] {
            assert!(valid_branch(bad).is_err(), "{bad:?} should be refused");
        }
        for good in ["main", "rma/chat-1a2b3c4d", "feature/x_y-1.2"] {
            assert_eq!(valid_branch(good).unwrap(), good);
        }
    }

    #[test]
    fn a_remote_url_never_carries_its_credentials_to_the_console() {
        assert_eq!(
            safe_url("https://user:ghp_secret@github.com/o/r.git"),
            "https://github.com/o/r.git"
        );
        assert_eq!(safe_url("git@github.com:o/r.git"), "git@github.com:o/r.git");
        assert!(is_github("git@github.com:o/r.git"));
        assert!(is_github("https://github.com/o/r"));
        assert!(!is_github("https://gitlab.com/o/r"));
    }

    #[test]
    fn records_survive_a_round_trip_and_dropping_one_keeps_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let a = SessionId::new();
        let b = SessionId::new();
        let wt = |n: &str| ChatWorktree {
            path: dir.path().join(n),
            branch: format!("{BRANCH_PREFIX}{n}"),
            base_sha: "abc".into(),
            base_branch: Some("main".into()),
            repo: dir.path().join("repo"),
            origin: dir.path().join("repo"),
            created_at: 1,
        };
        put_record(dir.path(), &a, wt("a")).unwrap();
        put_record(dir.path(), &b, wt("b")).unwrap();
        assert_eq!(record(dir.path(), &a), Some(wt("a")));
        drop_record(dir.path(), &a).unwrap();
        assert_eq!(record(dir.path(), &a), None);
        assert_eq!(record(dir.path(), &b), Some(wt("b")));
    }

    async fn sh(dir: &Path, args: &[&str]) -> String {
        git_text(dir, args)
            .await
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }

    /// A repository with one commit, an identity, and a bare remote.
    async fn a_repo(root: &Path) -> (PathBuf, PathBuf) {
        let repo = root.join("repo");
        let bare = root.join("remote.git");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        sh(root, &["init", "-q", "--bare", bare.to_str().unwrap()]).await;
        sh(&repo, &["init", "-q", "-b", "main"]).await;
        sh(&repo, &["config", "user.email", "test@example.com"]).await;
        sh(&repo, &["config", "user.name", "Test"]).await;
        sh(&repo, &["config", "core.autocrlf", "false"]).await;
        std::fs::write(repo.join("src/a.txt"), "one\n").unwrap();
        sh(&repo, &["add", "-A"]).await;
        sh(&repo, &["commit", "-q", "-m", "first"]).await;
        sh(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]).await;
        (repo, bare)
    }

    #[tokio::test]
    async fn a_chat_worktree_starts_in_the_same_subfolder_on_its_own_branch_and_leaves_the_folder_alone()
     {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        let data = tmp.path().join("data");
        std::fs::write(repo.join("src/a.txt"), "uncommitted\n").unwrap();
        let made = create_worktree(&data, &repo.join("src")).await.unwrap();
        assert!(made.record.branch.starts_with(BRANCH_PREFIX));
        assert!(made.record.path.starts_with(data.join(WORKTREE_DIR)));
        assert_eq!(made.start, made.record.path.join("src"));
        assert_eq!(made.record.base_branch.as_deref(), Some("main"));
        assert_eq!(
            std::fs::read_to_string(made.start.join("a.txt")).unwrap(),
            "one\n"
        );
        assert!(
            made.notes
                .iter()
                .any(|n| n.contains("1 uncommitted change"))
        );
        // The user's folder keeps its branch and its change.
        assert_eq!(
            sh(&repo, &["branch", "--show-current"]).await.trim(),
            "main"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("src/a.txt")).unwrap(),
            "uncommitted\n"
        );
        discard_worktree(&made.record).await;
        assert!(!made.record.path.exists());
        assert!(
            sh(&repo, &["branch", "--list", &made.record.branch])
                .await
                .trim()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_folder_outside_git_cannot_have_a_worktree() {
        let tmp = tempfile::tempdir().unwrap();
        let err = create_worktree(&tmp.path().join("data"), tmp.path())
            .await
            .err()
            .unwrap();
        assert!(err.contains("not in a git repository"), "{err}");
    }

    #[tokio::test]
    async fn a_subfolder_that_looks_like_a_repository_gets_no_worktree() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        let src = repo.join("src");
        sh(&src, &["init", "-q", "--bare", "."]).await;
        let data = tmp.path().join("data");
        let err = create_worktree(&data, &src).await.err().unwrap();
        assert!(err.contains("not in a git repository"), "{err}");
        assert!(create_worktree(&data, &repo).await.is_ok());
    }

    #[tokio::test]
    async fn a_worktree_with_a_repository_inside_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        let made = create_worktree(&tmp.path().join("data"), &repo)
            .await
            .unwrap();
        let wt = made.record.path.clone();
        assert_eq!(removal_blocker(&wt, true).await.unwrap(), None);
        let sub = wt.join("lib");
        std::fs::create_dir(&sub).unwrap();
        sh(&sub, &["init", "-q", "-b", "main"]).await;
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        let commit = ["commit", "-q", "--allow-empty", "-m", "lib"];
        sh(&sub, &[&who[..], &commit].concat()).await;
        sh(&wt, &["add", "lib"]).await;
        sh(&wt, &["commit", "-q", "-m", "with lib"]).await;
        let blocked = removal_blocker(&wt, true).await.unwrap().unwrap();
        assert_eq!(blocked["code"], "repositories");
        let said = blocked["error"].as_str().unwrap();
        assert!(said.contains("(lib)"), "{said}");
        assert!(said.contains(&wt.display().to_string()), "{said}");
    }

    #[tokio::test]
    async fn the_diff_shows_untracked_files_and_leaves_the_staging_area_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        std::fs::write(repo.join("src/a.txt"), "two\n").unwrap();
        std::fs::write(repo.join("new.txt"), "hello\n").unwrap();
        assert_eq!(changed_files(&repo).await.unwrap(), 2);
        let before = sh(&repo, &["diff", "--cached", "--name-only"]).await;
        let (diff, truncated) = working_diff(&tmp.path().join("data"), &repo).await.unwrap();
        assert!(!truncated);
        assert!(diff.contains("+two"), "{diff}");
        assert!(
            diff.contains("new file mode") && diff.contains("+hello"),
            "{diff}"
        );
        assert_eq!(
            sh(&repo, &["diff", "--cached", "--name-only"]).await,
            before
        );
        assert!(
            sh(&repo, &["status", "--porcelain"])
                .await
                .contains("?? new.txt")
        );
    }

    #[tokio::test]
    async fn push_sets_the_upstream_the_first_time_and_refuses_a_detached_head() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, bare) = a_repo(tmp.path()).await;
        let made = create_worktree(&tmp.path().join("data"), &repo)
            .await
            .unwrap();
        let wt = made.record.path.clone();
        std::fs::write(wt.join("b.txt"), "b\n").unwrap();
        sh(&wt, &["add", "-A"]).await;
        sh(&wt, &["commit", "-q", "-m", "second"]).await;
        let pushed = push(&wt).await.unwrap();
        assert_eq!(pushed["branch"], made.record.branch.as_str());
        // It has no `.git`, so it is named.
        let remote_head = ["--git-dir=.", "rev-parse", &made.record.branch];
        let remote_head = sh(&bare, &remote_head).await;
        assert_eq!(remote_head, sh(&wt, &["rev-parse", "HEAD"]).await);
        let raw = git_text(&wt, &["status", "--porcelain=v2", "--branch", "-z"])
            .await
            .unwrap();
        let status = parse_porcelain_v2(&raw);
        assert_eq!(
            status.upstream,
            Some(format!("origin/{}", made.record.branch))
        );
        assert_eq!(status.ahead, 0);
        sh(&wt, &["checkout", "-q", "--detach"]).await;
        let (code, _) = push(&wt).await.err().unwrap();
        assert_eq!(code, StatusCode::CONFLICT);
    }

    #[test]
    fn a_push_names_its_refspec_and_never_forces() {
        assert_eq!(
            push_refspec("main", None).unwrap(),
            "refs/heads/main:refs/heads/main"
        );
        assert_eq!(
            push_refspec("rma/chat-1", Some("refs/heads/feature")).unwrap(),
            "refs/heads/rma/chat-1:refs/heads/feature"
        );
        // A branch name git allows but a stricter rule would refuse.
        assert!(push_refspec("deps/@types/node-1.2", None).is_ok());
        for bad in ["", "a:b", "-f"] {
            assert!(push_refspec(bad, None).is_err(), "{bad:?}");
        }
        assert!(push_refspec("main", Some("refs/tags/v1")).is_err());
        assert!(!push_refspec("main", None).unwrap().starts_with('+'));
    }

    /// Git keeps a file's time in seconds, so a change in the second the index
    /// was written in shows only by reading the file again.
    #[tokio::test]
    async fn a_change_of_equal_length_in_the_second_of_a_commit_is_seen() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        let file = repo.join("tax.txt");
        let then = std::time::SystemTime::now() - Duration::from_secs(60);
        let date = |path: &Path| {
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(then).unwrap();
        };
        std::fs::write(&file, "7%\n").unwrap();
        date(&file);
        sh(&repo, &["add", "-A"]).await;
        sh(&repo, &["commit", "-q", "-m", "tax"]).await;
        std::fs::write(&file, "9%\n").unwrap();
        date(&file);
        date(&repo.join(".git/index"));

        let data = tmp.path().join("data");
        let (diff, _) = working_diff(&data, &repo).await.unwrap();
        assert!(diff.contains("+9%"), "{diff}");
        let tree = tree_of(&data, &repo).await.unwrap();
        let held = git_text(&repo, &["show", &format!("{tree}:tax.txt")]).await;
        assert_eq!(held.unwrap().trim(), "9%");
    }

    #[test]
    fn paths_compare_the_way_git_and_windows_both_spell_them() {
        assert_eq!(path_key("C:/a/b/"), path_key(r"C:\a\b"));
        assert_eq!(path_key(r"\\?\C:\a\b"), path_key("C:/a/b"));
    }

    #[tokio::test]
    async fn removal_is_blocked_by_ignored_files_until_they_are_named() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        std::fs::write(repo.join(".gitignore"), ".env\n").unwrap();
        sh(&repo, &["add", "-A"]).await;
        sh(&repo, &["commit", "-q", "-m", "ignore"]).await;
        let made = create_worktree(&tmp.path().join("data"), &repo)
            .await
            .unwrap();
        let wt = made.record.path.clone();
        assert!(removal_blocker(&wt, false).await.unwrap().is_none());
        std::fs::write(wt.join(".env"), "SECRET=1\n").unwrap();
        let refusal = removal_blocker(&wt, false).await.unwrap().unwrap();
        assert_eq!(refusal["code"], "ignored-files");
        assert_eq!(refusal["ignored"][0], ".env");
        assert!(removal_blocker(&wt, true).await.unwrap().is_none());
        assert!(registered(&repo, &wt).await.unwrap());
    }

    #[tokio::test]
    async fn removal_is_blocked_by_commits_only_a_detached_head_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        let made = create_worktree(&tmp.path().join("data"), &repo)
            .await
            .unwrap();
        let wt = made.record.path.clone();
        // Detached at a commit a branch holds: nothing would be lost.
        sh(&wt, &["checkout", "-q", "--detach"]).await;
        assert!(removal_blocker(&wt, false).await.unwrap().is_none());
        std::fs::write(wt.join("orphan.txt"), "x\n").unwrap();
        sh(&wt, &["add", "-A"]).await;
        sh(&wt, &["commit", "-q", "-m", "orphan"]).await;
        let refusal = removal_blocker(&wt, false).await.unwrap().unwrap();
        assert_eq!(refusal["code"], "detached");
    }

    #[tokio::test]
    async fn after_a_push_the_pull_request_still_has_the_branch_commits() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        let made = create_worktree(&tmp.path().join("data"), &repo)
            .await
            .unwrap();
        let wt = made.record.path.clone();
        std::fs::write(wt.join("c.txt"), "c\n").unwrap();
        sh(&wt, &["add", "-A"]).await;
        sh(&wt, &["commit", "-q", "-m", "third"]).await;
        push(&wt).await.unwrap();
        let base = pr_base(&wt, Some("origin"), Some(&made.record.base_sha)).await;
        let commits = commits_since(&wt, base.as_deref()).await;
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "third");
    }

    #[test]
    fn a_records_file_that_does_not_parse_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RECORDS_FILE), "{ not json").unwrap();
        let chat = SessionId::new();
        let wt = ChatWorktree {
            path: dir.path().join("w"),
            branch: "rma/chat-x".into(),
            base_sha: "abc".into(),
            base_branch: None,
            repo: dir.path().join("r"),
            origin: dir.path().join("r"),
            created_at: 1,
        };
        assert!(put_record(dir.path(), &chat, wt).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(RECORDS_FILE)).unwrap(),
            "{ not json"
        );
        assert_eq!(record(dir.path(), &chat), None);
    }
}
