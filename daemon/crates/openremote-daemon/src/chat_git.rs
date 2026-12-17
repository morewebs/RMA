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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openremote_core::{Session, SessionId, SessionStatus};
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

fn load_records(data_dir: &Path) -> BTreeMap<String, ChatWorktree> {
    std::fs::read(records_path(data_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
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
    load_records(data_dir).remove(&chat.to_string())
}

pub fn put_record(data_dir: &Path, chat: &SessionId, wt: ChatWorktree) -> Result<(), String> {
    let _guard = RECORDS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut records = load_records(data_dir);
    records.insert(chat.to_string(), wt);
    save_records(data_dir, &records)
}

fn drop_record(data_dir: &Path, chat: &SessionId) -> Result<(), String> {
    let _guard = RECORDS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut records = load_records(data_dir);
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
async fn git(dir: &Path, args: &[&str], run: Run<'_>) -> Result<Output, String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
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
    let work = async move {
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "git is not installed on this machine".to_string()
            } else {
                format!("could not run git: {e}")
            }
        })?;
        if let (Some(text), Some(mut stdin)) = (run.stdin, child.stdin.take()) {
            stdin
                .write_all(text.as_bytes())
                .await
                .map_err(|e| format!("could not write to git: {e}"))?;
            drop(stdin);
        }
        let mut stdout = child.stdout.take().ok_or("git gave no output")?;
        let mut stderr = child.stderr.take().ok_or("git gave no output")?;
        let mut out = Vec::new();
        let mut err = Vec::new();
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
        let status = child
            .wait()
            .await
            .map_err(|e| format!("git did not finish: {e}"))?;
        Ok::<_, String>((status, out, err))
    };
    let (status, mut out, err) = tokio::time::timeout(deadline, work)
        .await
        .map_err(|_| format!("git took longer than {} s", deadline.as_secs()))??;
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

async fn git_text(dir: &Path, args: &[&str]) -> Result<String, String> {
    git(dir, args, Run::default()).await.map(|o| o.stdout)
}

/// One mutating git operation per machine at a time: a commit and a push of
/// one repository must not interleave, and two chats in worktrees of one
/// repository share its object store.
fn write_gate() -> &'static tokio::sync::Mutex<()> {
    static GATE: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| tokio::sync::Mutex::new(()))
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

/// Make a new worktree on a new branch from the commit `folder` is at.
pub async fn create_worktree(data_dir: &Path, folder: &Path) -> Result<Created, String> {
    let place = crate::git_place::place(folder).ok_or_else(|| {
        format!(
            "{} is not in a git repository, so a chat there can't have a worktree of its own",
            folder.display()
        )
    })?;
    let base_sha = git_text(folder, &["rev-parse", "--verify", "HEAD"])
        .await
        .map_err(|_| {
            "this repository has no commit yet, so there is nothing to start a worktree from"
                .to_string()
        })?
        .trim()
        .to_string();
    let short = uuid::Uuid::new_v4().simple().to_string();
    let short = &short[..8];
    let branch = format!("{BRANCH_PREFIX}{short}");
    let root = data_dir.join(WORKTREE_DIR);
    std::fs::create_dir_all(&root)
        .map_err(|e| format!("could not make {}: {e}", root.display()))?;
    let path = root.join(format!("c-{short}"));
    let path_text = path.to_string_lossy().into_owned();
    let _gate = write_gate().lock().await;
    git(
        folder,
        &["worktree", "add", "-b", &branch, &path_text, &base_sha],
        Run {
            timeout: Some(WRITE_TIMEOUT),
            ..Run::default()
        },
    )
    .await
    .map_err(|e| format!("git could not make the worktree: {e}"))?;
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
    if let Ok(status) = git_text(folder, &["status", "--porcelain"]).await {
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
    let _gate = write_gate().lock().await;
    let path = wt.path.to_string_lossy().into_owned();
    if git(
        &wt.origin,
        &["worktree", "remove", &path],
        Run {
            timeout: Some(WRITE_TIMEOUT),
            ..Run::default()
        },
    )
    .await
    .is_ok()
    {
        let _ = git_text(&wt.origin, &["branch", "-d", &wt.branch]).await;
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

#[derive(Serialize)]
struct Commit {
    sha: String,
    subject: String,
}

/// The commits this branch has that its target does not: its upstream's,
/// else the commit its RMA worktree started from.
async fn commits_ahead(top: &Path, upstream: Option<&str>, base: Option<&str>) -> Vec<Commit> {
    let range = match (upstream, base) {
        (Some(_), _) => "@{upstream}..HEAD".to_string(),
        (None, Some(base)) => format!("{base}..HEAD"),
        (None, None) => return Vec::new(),
    };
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
    let ahead = commits_ahead(
        &top,
        status.upstream.as_deref(),
        worktree.map(|wt| wt.base_sha.as_str()),
    )
    .await;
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

/// The real diff of a folder's working tree against `HEAD`, untracked files
/// included. It goes through a copy of the index, so what the user staged is
/// never touched.
pub async fn working_diff(data_dir: &Path, top: &Path) -> Result<(String, bool), String> {
    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let against = match git_text(top, &["rev-parse", "--verify", "-q", "HEAD"]).await {
        Ok(sha) if !sha.trim().is_empty() => sha.trim().to_string(),
        _ => EMPTY_TREE.to_string(),
    };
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
        std::fs::copy(&index, &tmp).map_err(|e| format!("could not copy the index: {e}"))?;
    }
    let env = || vec![("GIT_INDEX_FILE", tmp.clone().into_os_string())];
    let result = async {
        git(
            top,
            &["add", "-A", "--", "."],
            Run {
                envs: env(),
                timeout: Some(WRITE_TIMEOUT),
                ..Run::default()
            },
        )
        .await?;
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

// ---- Commit ----

#[derive(Deserialize)]
struct CommitBody {
    message: String,
}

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
    let _gate = write_gate().lock().await;
    let write = Run {
        timeout: Some(WRITE_TIMEOUT),
        ..Run::default()
    };
    if let Err(e) = git(&top, &["add", "-A", "--", "."], write).await {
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
            timeout: Some(WRITE_TIMEOUT),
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
    let branch = valid_branch(&branch).map_err(|e| (StatusCode::CONFLICT, e))?;
    let remote = push_remote(top, &branch).await.ok_or((
        StatusCode::CONFLICT,
        "this repository has no remote to push to".to_string(),
    ))?;
    let has_upstream = git_text(
        top,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .await
    .is_ok();
    let args: Vec<&str> = if has_upstream {
        vec!["push", "--porcelain"]
    } else {
        vec!["push", "--porcelain", "-u", &remote, &branch]
    };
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
    let _gate = write_gate().lock().await;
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
    let _gate = write_gate().lock().await;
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

/// `POST /sessions/{id}/git/worktree/remove` - finish a worktree chat: move
/// it back to the folder it came from, remove the worktree when it holds no
/// uncommitted work, and delete its branch only when that branch is merged.
async fn post_remove_worktree(
    State(app): State<Arc<App>>,
    AxumPath(id): AxumPath<String>,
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
    if wt.path.is_dir() {
        match git_text(&wt.path, &["--no-optional-locks", "status", "--porcelain"]).await {
            Ok(s) => {
                let changed = s.lines().filter(|l| !l.trim().is_empty()).count();
                if changed > 0 {
                    return json_error(
                        StatusCode::CONFLICT,
                        &format!(
                            "the worktree has {changed} uncommitted change(s) - commit them, or discard them, first"
                        ),
                    );
                }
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
    let _gate = write_gate().lock().await;
    if wt.path.is_dir() {
        let path = wt.path.to_string_lossy().into_owned();
        if let Err(e) = git(
            &wt.repo,
            &["worktree", "remove", &path],
            Run {
                timeout: Some(WRITE_TIMEOUT),
                ..Run::default()
            },
        )
        .await
        {
            return json_error(
                StatusCode::CONFLICT,
                &format!("the chat moved back, but git kept the worktree: {e}"),
            );
        }
    } else {
        let _ = git_text(&wt.repo, &["worktree", "prune"]).await;
    }
    // The branch goes only when the checkout the chat came from already has
    // every commit on it. `git branch -d` alone would also take a branch that
    // is merged only into its own upstream, leaving its work on the remote
    // and nowhere on this machine.
    let merged = git_text(
        &wt.repo,
        &["merge-base", "--is-ancestor", &wt.branch, "HEAD"],
    )
    .await
    .is_ok();
    let deleted = merged
        && git_text(&wt.repo, &["branch", "-d", &wt.branch])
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
    let note = match &branch_kept {
        Some(kept) => format!("The worktree is removed. {kept}"),
        None => format!("The worktree is removed, and branch {} with it.", wt.branch),
    };
    let _ = app.supervisor.append_note(&session.id, note.clone());
    Json(json!({
        "removed": true,
        "branch": wt.branch,
        "branch_kept": branch_kept.is_some(),
        "note": note,
    }))
    .into_response()
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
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
    async fn the_diff_shows_untracked_files_and_leaves_the_staging_area_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = a_repo(tmp.path()).await;
        std::fs::write(repo.join("src/a.txt"), "two\n").unwrap();
        std::fs::write(repo.join("new.txt"), "hello\n").unwrap();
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
        let remote_head = sh(&bare, &["rev-parse", &made.record.branch]).await;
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
}
