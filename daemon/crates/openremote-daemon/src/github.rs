//! Local GitHub CLI (`gh`) adapter for issues, pull requests, CI checks, and
//! review-comment fix loops.
//!
//! Uses the user's already-authenticated local `gh` binary with no extra OAuth
//! flow or cloud token storage. All subprocess output is strictly bounded while
//! reading, prompts and PR bodies never ride raw argv flags, and HTTP routes
//! exposed by `router()` are local-console only.

use std::collections::HashMap;
use std::future::Future;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// Default wall-clock deadline for one `gh` CLI invocation.
pub const DEFAULT_GH_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum stdout bytes buffered from a single `gh` call (2 MiB).
pub const MAX_GH_STDOUT_BYTES: usize = 2 * 1024 * 1024;

/// Maximum stderr bytes buffered from a single `gh` call (64 KiB).
pub const MAX_GH_STDERR_BYTES: usize = 64 * 1024;

/// Maximum bytes kept in each failing CI check log tail (8 KiB).
pub const DEFAULT_LOG_TAIL_BYTES: usize = 8 * 1024;

/// Default and maximum issue/PR list limits.
pub const DEFAULT_LIST_LIMIT: u32 = 30;
pub const MAX_LIST_LIMIT: u32 = 100;

/// Maximum HTTP POST request body accepted by `/github/*` routes (1 MiB).
pub const MAX_GITHUB_HTTP_BODY_BYTES: usize = 1024 * 1024;

/// Errors produced by `GithubClient`.
#[derive(Debug, thiserror::Error)]
pub enum GithubError {
    #[error("GitHub CLI (`gh`) is not installed or not on PATH")]
    GhNotInstalled,
    #[error("invalid GitHub request parameter: {0}")]
    InvalidInput(String),
    #[error("GitHub CLI timed out after {0}s")]
    Timeout(u64),
    #[error("GitHub CLI command failed: {0}")]
    CommandFailed(String),
    #[error("could not parse GitHub CLI output: {0}")]
    Parse(String),
    #[error("GitHub CLI io error: {0}")]
    Io(#[from] std::io::Error),
}

/// One validated `gh` CLI invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhInvocation {
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub stdin: Option<String>,
    pub timeout: Duration,
}

/// Bounded output returned by a `GhRunner`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GhCommandOutput {
    pub status_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
}

/// Abstraction over running `gh` so HTTP and formatting logic stay testable
/// without spawning external tools or touching the network.
pub trait GhRunner: Send + Sync {
    fn run<'a>(
        &'a self,
        invocation: GhInvocation,
    ) -> Pin<Box<dyn Future<Output = Result<GhCommandOutput, GithubError>> + Send + 'a>>;
}

/// Real subprocess runner backed by the local `gh` executable.
#[derive(Clone, Debug)]
pub struct SystemGhRunner {
    binary: PathBuf,
}

impl Default for SystemGhRunner {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("gh"),
        }
    }
}

impl SystemGhRunner {
    pub fn with_binary(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }
}

impl GhRunner for SystemGhRunner {
    fn run<'a>(
        &'a self,
        invocation: GhInvocation,
    ) -> Pin<Box<dyn Future<Output = Result<GhCommandOutput, GithubError>> + Send + 'a>> {
        let binary = self.binary.clone();
        Box::pin(async move {
            let mut cmd = Command::new(&binary);
            cmd.args(&invocation.args)
                .stdin(if invocation.stdin.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            // It runs git in that folder.
            let cwd = invocation.cwd.clone();
            let settings = move || openremote_machine::git::environment("git", cwd.as_deref());
            let settings = tokio::task::spawn_blocking(settings).await;
            cmd.envs(settings.map_err(std::io::Error::other)?);
            if let Some(cwd) = &invocation.cwd {
                cmd.current_dir(cwd);
            }
            #[cfg(windows)]
            cmd.creation_flags(openremote_harness::creation_flags());

            let mut child = match cmd.spawn() {
                Ok(child) => child,
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    return Err(GithubError::GhNotInstalled);
                }
                Err(err) => return Err(GithubError::Io(err)),
            };

            if let Some(payload) = invocation.stdin {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(payload.as_bytes()).await;
                    let _ = stdin.shutdown().await;
                }
            }

            let stdout_pipe = child
                .stdout
                .take()
                .ok_or_else(|| GithubError::CommandFailed("stdout pipe unavailable".into()))?;
            let stderr_pipe = child
                .stderr
                .take()
                .ok_or_else(|| GithubError::CommandFailed("stderr pipe unavailable".into()))?;

            let mut stdout_task =
                tokio::spawn(read_bounded_bytes(stdout_pipe, MAX_GH_STDOUT_BYTES));
            let mut stderr_task =
                tokio::spawn(read_bounded_bytes(stderr_pipe, MAX_GH_STDERR_BYTES));

            // One deadline for `gh` and for what it printed: a process it
            // leaves behind can hold the pipes open long after it has ended.
            let finished = tokio::time::timeout(invocation.timeout, async {
                let status = child.wait().await?;
                let gone = |_| std::io::Error::other("the output reader stopped");
                let stdout = (&mut stdout_task).await.map_err(gone)??;
                let stderr = (&mut stderr_task).await.map_err(gone)??;
                Ok::<_, std::io::Error>((status, stdout, stderr))
            })
            .await;
            let (status, (stdout_bytes, stdout_truncated), (stderr_bytes, _)) = match finished {
                Ok(Ok(finished)) => finished,
                failed => {
                    openremote_harness::kill_tree(&mut child).await;
                    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                    stdout_task.abort();
                    stderr_task.abort();
                    return Err(match failed {
                        Ok(Err(err)) => GithubError::Io(err),
                        _ => GithubError::Timeout(invocation.timeout.as_secs()),
                    });
                }
            };

            Ok(GhCommandOutput {
                status_code: status.code(),
                stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
                stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
                stdout_truncated,
            })
        })
    }
}

/// Reads all bytes from `reader` so the child never blocks on a full pipe,
/// keeping at most `max_bytes` in memory.
async fn read_bounded_bytes(
    mut reader: impl AsyncRead + Unpin,
    max_bytes: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        if out.len() < max_bytes {
            let room = max_bytes - out.len();
            let take = room.min(n);
            out.extend_from_slice(&chunk[..take]);
            if take < n {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    Ok((out, truncated))
}

/// A GitHub issue returned by `list_issues`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubIssue {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// A GitHub pull request returned by `list_prs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubPullRequest {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_ref: Option<String>,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_decision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Coarse CI check outcome bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Fail,
    Pending,
    Skipping,
    Unknown,
}

impl CheckStatus {
    fn from_gh(bucket: Option<&str>, state: &str) -> Self {
        match bucket.map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("pass") => return Self::Pass,
            Some("fail") | Some("cancel") => return Self::Fail,
            Some("pending") => return Self::Pending,
            Some("skipping") => return Self::Skipping,
            _ => {}
        }
        match state.to_ascii_uppercase().as_str() {
            "SUCCESS" | "PASS" => Self::Pass,
            "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "FAIL" => {
                Self::Fail
            }
            "PENDING" | "QUEUED" | "IN_PROGRESS" | "EXPECTED" => Self::Pending,
            "SKIPPED" | "NEUTRAL" => Self::Skipping,
            _ => Self::Unknown,
        }
    }

    pub fn is_failure(self) -> bool {
        self == Self::Fail
    }
}

/// One CI check on a pull request, with an optional bounded failure log tail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCheck {
    pub name: String,
    pub state: String,
    pub bucket: CheckStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_tail: Option<String>,
}

/// One review comment or review body attached to a pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReviewComment {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default)]
    pub is_review_summary: bool,
    /// Its thread on the code was marked resolved.
    #[serde(default)]
    pub resolved: bool,
    /// The code it is about has changed since.
    #[serde(default)]
    pub outdated: bool,
}

/// The threads on a pull request's lines of code. `gh pr view` has only the
/// reviews' own texts and the general comments, so these are asked for apart.
const REVIEW_THREADS_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$endCursor:String){\
repository(owner:$owner,name:$name){pullRequest(number:$number){\
reviewThreads(first:50,after:$endCursor){pageInfo{hasNextPage endCursor} \
nodes{isResolved isOutdated path line originalLine \
comments(first:50){nodes{id body url createdAt author{login}}}}}}}}";

/// Inputs for drafting a commit message and pull request description for an App.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPrDraftInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_summary: Option<String>,
    pub diff_excerpt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_issue: Option<u64>,
}

/// Selection of PR feedback to package into a chat prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixPromptKind {
    FailingChecks,
    ReviewComments,
    #[default]
    Both,
}

/// High-level local `gh` client.
#[derive(Clone)]
pub struct GithubClient {
    runner: Arc<dyn GhRunner>,
    timeout: Duration,
    log_tail_bytes: usize,
}

impl Default for GithubClient {
    fn default() -> Self {
        Self::new(Arc::new(SystemGhRunner::default()))
    }
}

impl GithubClient {
    pub fn new(runner: Arc<dyn GhRunner>) -> Self {
        Self {
            runner,
            timeout: DEFAULT_GH_TIMEOUT,
            log_tail_bytes: DEFAULT_LOG_TAIL_BYTES,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_log_tail_bytes(mut self, bytes: usize) -> Self {
        self.log_tail_bytes = bytes.max(256);
        self
    }

    /// Lists issues in the target repository or working directory.
    pub async fn list_issues(
        &self,
        repo: Option<&str>,
        cwd: Option<&Path>,
        state: Option<&str>,
        label: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Vec<GithubIssue>, GithubError> {
        let repo = validate_opt_repo(repo)?;
        let cwd = validate_opt_cwd(cwd)?;
        let state = validate_issue_state(state.unwrap_or("open"))?;
        let label = validate_opt_label(label)?;
        let limit = clamp_limit(limit);

        let mut args = vec![
            "issue".into(),
            "list".into(),
            "--state".into(),
            state.into(),
            "--limit".into(),
            limit.to_string(),
            "--json".into(),
            "number,title,state,url,author,labels,body,updatedAt".into(),
        ];
        if let Some(label) = label {
            args.push("--label".into());
            args.push(label);
        }
        push_repo_flag(&mut args, repo.as_deref());

        let out = self.exec_checked(args, cwd, None).await?;
        let raw: Value =
            serde_json::from_str(&out.stdout).map_err(|e| GithubError::Parse(e.to_string()))?;
        let items = raw
            .as_array()
            .ok_or_else(|| GithubError::Parse("expected JSON array for issues".into()))?;
        Ok(items.iter().filter_map(parse_issue).collect())
    }

    /// Lists pull requests in the target repository or working directory.
    pub async fn list_prs(
        &self,
        repo: Option<&str>,
        cwd: Option<&Path>,
        state: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Vec<GithubPullRequest>, GithubError> {
        let repo = validate_opt_repo(repo)?;
        let cwd = validate_opt_cwd(cwd)?;
        let state = validate_pr_state(state.unwrap_or("open"))?;
        let limit = clamp_limit(limit);

        let mut args = vec![
            "pr".into(),
            "list".into(),
            "--state".into(),
            state.into(),
            "--limit".into(),
            limit.to_string(),
            "--json".into(),
            "number,title,state,url,author,headRefName,baseRefName,isDraft,reviewDecision,updatedAt"
                .into(),
        ];
        push_repo_flag(&mut args, repo.as_deref());

        let out = self.exec_checked(args, cwd, None).await?;
        let raw: Value =
            serde_json::from_str(&out.stdout).map_err(|e| GithubError::Parse(e.to_string()))?;
        let items = raw
            .as_array()
            .ok_or_else(|| GithubError::Parse("expected JSON array for pull requests".into()))?;
        Ok(items.iter().filter_map(parse_pr).collect())
    }

    /// Returns CI checks for a pull request, optionally fetching bounded failed
    /// log tails for failing GitHub Actions runs.
    pub async fn pr_checks(
        &self,
        repo: Option<&str>,
        cwd: Option<&Path>,
        number: u64,
        include_failed_logs: bool,
    ) -> Result<Vec<PrCheck>, GithubError> {
        validate_pr_number(number)?;
        let repo = validate_opt_repo(repo)?;
        let cwd = validate_opt_cwd(cwd)?;

        let mut args = vec![
            "pr".into(),
            "checks".into(),
            "--json".into(),
            "name,state,bucket,workflow,link".into(),
        ];
        push_repo_flag(&mut args, repo.as_deref());
        args.push("--".into());
        args.push(number.to_string());

        // `gh pr checks` returns exit code 8 when checks are failing/pending
        // while still printing valid JSON on stdout.
        let out = self
            .runner
            .run(GhInvocation {
                args,
                cwd: cwd.clone(),
                stdin: None,
                timeout: self.timeout,
            })
            .await?;
        if !matches!(out.status_code, Some(0) | Some(8)) {
            return Err(command_error(&out));
        }

        let raw: Value =
            serde_json::from_str(&out.stdout).map_err(|e| GithubError::Parse(e.to_string()))?;
        let items = raw
            .as_array()
            .ok_or_else(|| GithubError::Parse("expected JSON array for PR checks".into()))?;
        let mut checks: Vec<PrCheck> = items.iter().filter_map(parse_check).collect();

        if include_failed_logs {
            let mut log_cache: HashMap<String, Option<String>> = HashMap::new();
            for check in &mut checks {
                if !check.bucket.is_failure() {
                    continue;
                }
                let Some(run_id) = check.run_id.clone() else {
                    continue;
                };
                if let Some(cached) = log_cache.get(&run_id) {
                    check.log_tail = cached.clone();
                    continue;
                }
                let fetched = self
                    .fetch_failed_run_log(repo.as_deref(), cwd.as_deref(), &run_id)
                    .await;
                log_cache.insert(run_id, fetched.clone());
                check.log_tail = fetched;
            }
        }

        Ok(checks)
    }

    async fn fetch_failed_run_log(
        &self,
        repo: Option<&str>,
        cwd: Option<&Path>,
        run_id: &str,
    ) -> Option<String> {
        if validate_run_id(run_id).is_err() {
            return None;
        }
        let mut args = vec!["run".into(), "view".into(), "--log-failed".into()];
        push_repo_flag(&mut args, repo);
        args.push("--".into());
        args.push(run_id.to_owned());

        let out = self
            .runner
            .run(GhInvocation {
                args,
                cwd: cwd.map(Path::to_path_buf),
                stdin: None,
                timeout: self.timeout,
            })
            .await
            .ok()?;
        if out.status_code != Some(0) {
            return None;
        }
        let trimmed = out.stdout.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(tail_utf8(trimmed, self.log_tail_bytes))
    }

    /// Returns the comments on a pull request's lines of code, thread by
    /// thread, then its review summaries and general comments.
    pub async fn pr_review_comments(
        &self,
        repo: Option<&str>,
        cwd: Option<&Path>,
        number: u64,
    ) -> Result<Vec<PrReviewComment>, GithubError> {
        validate_pr_number(number)?;
        let repo = validate_opt_repo(repo)?;
        let cwd = validate_opt_cwd(cwd)?;

        let mut args = vec![
            "pr".into(),
            "view".into(),
            "--json".into(),
            "reviews,comments,url".into(),
        ];
        push_repo_flag(&mut args, repo.as_deref());
        args.push("--".into());
        args.push(number.to_string());

        let out = self.exec_checked(args, cwd.clone(), None).await?;
        let raw: Value =
            serde_json::from_str(&out.stdout).map_err(|e| GithubError::Parse(e.to_string()))?;

        // The pull request's own address says where it is, on GitHub
        // Enterprise too, and in a folder that names several remotes.
        let place = raw
            .get("url")
            .and_then(Value::as_str)
            .and_then(pr_place)
            .ok_or_else(|| GithubError::Parse("the pull request has no address".into()))?;
        let mut comments = self.review_threads(&place, cwd, number).await?;
        if let Some(list) = raw.get("reviews").and_then(Value::as_array) {
            for (idx, item) in list.iter().enumerate() {
                if let Some(comment) = parse_review_entry(item, idx, true) {
                    comments.push(comment);
                }
            }
        }
        if let Some(list) = raw.get("comments").and_then(Value::as_array) {
            for (idx, item) in list.iter().enumerate() {
                if let Some(comment) = parse_review_entry(item, idx, false) {
                    comments.push(comment);
                }
            }
        }
        Ok(comments)
    }

    async fn review_threads(
        &self,
        place: &PrPlace,
        cwd: Option<PathBuf>,
        number: u64,
    ) -> Result<Vec<PrReviewComment>, GithubError> {
        let args = vec![
            "api".into(),
            "graphql".into(),
            "--hostname".into(),
            place.host.clone(),
            "--paginate".into(),
            "-f".into(),
            format!("query={REVIEW_THREADS_QUERY}"),
            "-f".into(),
            format!("owner={}", place.owner),
            "-f".into(),
            format!("name={}", place.name),
            "-F".into(),
            format!("number={number}"),
        ];
        let out = self.exec_checked(args, cwd, None).await?;
        // `--paginate` prints one document per page, one after the other.
        let mut comments = Vec::new();
        for page in serde_json::Deserializer::from_str(&out.stdout).into_iter::<Value>() {
            let page = page.map_err(|e| GithubError::Parse(e.to_string()))?;
            let threads = page
                .pointer("/data/repository/pullRequest/reviewThreads/nodes")
                .and_then(Value::as_array)
                .ok_or_else(|| GithubError::Parse("no review threads in the answer".into()))?;
            for thread in threads {
                comments.extend(parse_review_thread(thread));
            }
        }
        Ok(comments)
    }

    /// Creates a pull request passing the body strictly via stdin (`--body-file -`)
    /// so user or App-generated prose never rides raw argv flags.
    pub async fn create_pr_with_stdin_body(
        &self,
        repo: Option<&str>,
        cwd: Option<&Path>,
        title: &str,
        body: &str,
        base: Option<&str>,
        draft: bool,
    ) -> Result<String, GithubError> {
        let title = title.trim();
        if title.is_empty()
            || title.len() > 256
            || title.starts_with('-')
            || title.chars().any(|ch| ch.is_control())
        {
            return Err(GithubError::InvalidInput(
                "pull request title must be 1..=256 printable characters and not start with '-'"
                    .into(),
            ));
        }
        let repo = validate_opt_repo(repo)?;
        let cwd = validate_opt_cwd(cwd)?;
        let base = match base.map(str::trim).filter(|s| !s.is_empty()) {
            Some(branch) => {
                validate_branch_name(branch)?;
                Some(branch.to_owned())
            }
            None => None,
        };

        let mut args = vec![
            "pr".into(),
            "create".into(),
            "--title".into(),
            title.to_owned(),
            "--body-file".into(),
            "-".into(),
        ];
        if let Some(branch) = base {
            args.push("--base".into());
            args.push(branch);
        }
        if draft {
            args.push("--draft".into());
        }
        push_repo_flag(&mut args, repo.as_deref());

        let out = self.exec_checked(args, cwd, Some(body.to_owned())).await?;
        Ok(out.stdout.trim().to_owned())
    }

    async fn exec_checked(
        &self,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        stdin: Option<String>,
    ) -> Result<GhCommandOutput, GithubError> {
        let out = self
            .runner
            .run(GhInvocation {
                args,
                cwd,
                stdin,
                timeout: self.timeout,
            })
            .await?;
        if out.status_code != Some(0) {
            return Err(command_error(&out));
        }
        Ok(out)
    }
}

/// Builds a structured prompt asking an App to draft a clean commit message and
/// pull request description from the current diff.
pub fn draft_commit_and_pr_prompt(input: &CommitPrDraftInput) -> String {
    let mut out = String::new();
    out.push_str(
        "Draft a concise commit message and pull request summary for the changes below.\n",
    );
    if let Some(branch) = input.branch.as_deref().filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("- Branch: `{}`\n", branch.trim()));
    }
    if let Some(base) = input
        .base_branch
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        out.push_str(&format!("- Base branch: `{}`\n", base.trim()));
    }
    if let Some(issue) = input.linked_issue {
        out.push_str(&format!("- Linked issue: `#{issue}`\n"));
    }
    if let Some(status) = input
        .status_summary
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        out.push_str("\n### Working tree summary\n");
        let fence = safe_fence(status);
        out.push_str(&format!("{fence}text\n{}\n{fence}\n", status.trim()));
    }
    out.push_str("\n### Diff excerpt\n");
    let excerpt = tail_utf8(input.diff_excerpt.trim(), 16 * 1024);
    let fence = safe_fence(&excerpt);
    out.push_str(&format!("{fence}diff\n{excerpt}\n{fence}\n"));
    out.push_str(
        "\nReturn:\n1. A conventional commit subject (<= 72 chars) and optional bullet body.\n2. A pull request title and concise Markdown description covering what changed and how it was verified.\n",
    );
    out
}

/// Formats failing CI checks and their bounded log tails into a focused prompt
/// ready to send straight back to an active chat.
pub fn format_failing_check_prompt(
    pr_number: u64,
    pr_title: Option<&str>,
    checks: &[PrCheck],
) -> String {
    let failing: Vec<&PrCheck> = checks.iter().filter(|c| c.bucket.is_failure()).collect();
    let title_suffix = pr_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|t| format!(" ({t})"))
        .unwrap_or_default();

    if failing.is_empty() {
        return format!("No failing CI checks were reported on PR #{pr_number}{title_suffix}.");
    }

    let mut out = format!(
        "Fix the failing CI check(s) on PR #{pr_number}{title_suffix} and explain the root cause before committing:\n"
    );
    for check in failing {
        out.push_str(&format!("\n### Check: {}", check.name));
        if let Some(workflow) = &check.workflow {
            out.push_str(&format!(" (workflow: {workflow})"));
        }
        out.push('\n');
        out.push_str(&format!("- State: `{}`\n", check.state));
        if let Some(link) = &check.link {
            out.push_str(&format!("- Link: {link}\n"));
        }
        if let Some(log) = &check.log_tail {
            let fence = safe_fence(log);
            out.push_str(&format!("{fence}text\n{log}\n{fence}\n"));
        }
    }
    out
}

/// Formats pull request review comments into a focused prompt for an App.
pub fn format_review_comment_prompt(
    pr_number: u64,
    pr_title: Option<&str>,
    comments: &[PrReviewComment],
) -> String {
    let title_suffix = pr_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|t| format!(" ({t})"))
        .unwrap_or_default();

    if comments.is_empty() {
        return format!(
            "No pull request review comments were found on PR #{pr_number}{title_suffix}."
        );
    }

    let mut out = format!(
        "Address the following review comments on PR #{pr_number}{title_suffix}, keeping changes minimal and verified:\n"
    );
    for (idx, comment) in comments.iter().enumerate() {
        let who = comment.author.as_deref().unwrap_or("reviewer");
        let anchor = match (&comment.path, comment.line) {
            (Some(path), Some(line)) => format!(" at `{path}:L{line}`"),
            (Some(path), None) => format!(" on `{path}`"),
            _ => String::new(),
        };
        let since = if comment.outdated {
            " (the code has changed since)"
        } else {
            ""
        };
        out.push_str(&format!("\n{}. **@{who}**{anchor}{since}:\n", idx + 1));
        let fence = safe_fence(&comment.body);
        out.push_str(&format!(
            "{fence}markdown\n{}\n{fence}\n",
            comment.body.trim()
        ));
    }
    out
}

/// Shared state for the standalone local-only `/github/*` router.
#[derive(Clone, Default)]
pub struct GithubState {
    pub client: GithubClient,
}

impl GithubState {
    pub fn new(client: GithubClient) -> Self {
        Self { client }
    }
}

/// Axum router exposing `/github/*` routes (mounted locally and on
/// `peer_router` under `PEER_ROUTES` `Tier::Machine`).
pub fn router(state: GithubState) -> Router {
    Router::new()
        .route("/github/issues", get(handle_list_issues))
        .route("/github/prs", get(handle_list_prs))
        .route("/github/prs/{number}/checks", get(handle_pr_checks))
        .route("/github/prs/{number}/comments", get(handle_pr_comments))
        .route(
            "/github/prs/{number}/fix-prompt",
            post(handle_pr_fix_prompt).layer(DefaultBodyLimit::max(MAX_GITHUB_HTTP_BODY_BYTES)),
        )
        .with_state(state)
}

#[derive(Deserialize)]
struct IssuesQuery {
    repo: Option<String>,
    cwd: Option<String>,
    state: Option<String>,
    label: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct PrsQuery {
    repo: Option<String>,
    cwd: Option<String>,
    state: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
struct ChecksQuery {
    repo: Option<String>,
    cwd: Option<String>,
    logs: Option<bool>,
}

#[derive(Deserialize)]
struct CommentsQuery {
    repo: Option<String>,
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct FixPromptBody {
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    kind: FixPromptKind,
    #[serde(default)]
    pr_title: Option<String>,
    #[serde(default = "default_true")]
    include_logs: bool,
}

fn default_true() -> bool {
    true
}

async fn handle_list_issues(
    State(state): State<GithubState>,
    Query(query): Query<IssuesQuery>,
) -> Response {
    let cwd = query.cwd.as_deref().map(Path::new);
    match state
        .client
        .list_issues(
            query.repo.as_deref(),
            cwd,
            query.state.as_deref(),
            query.label.as_deref(),
            query.limit,
        )
        .await
    {
        Ok(issues) => Json(json!({ "available": true, "issues": issues })).into_response(),
        Err(err) => github_error_response(err),
    }
}

async fn handle_list_prs(
    State(state): State<GithubState>,
    Query(query): Query<PrsQuery>,
) -> Response {
    let cwd = query.cwd.as_deref().map(Path::new);
    match state
        .client
        .list_prs(
            query.repo.as_deref(),
            cwd,
            query.state.as_deref(),
            query.limit,
        )
        .await
    {
        Ok(prs) => Json(json!({ "available": true, "prs": prs })).into_response(),
        Err(err) => github_error_response(err),
    }
}

async fn handle_pr_checks(
    State(state): State<GithubState>,
    AxumPath(number): AxumPath<u64>,
    Query(query): Query<ChecksQuery>,
) -> Response {
    let cwd = query.cwd.as_deref().map(Path::new);
    let include_logs = query.logs.unwrap_or(true);
    match state
        .client
        .pr_checks(query.repo.as_deref(), cwd, number, include_logs)
        .await
    {
        Ok(checks) => {
            let failing_count = checks.iter().filter(|c| c.bucket.is_failure()).count();
            Json(json!({
                "available": true,
                "pr_number": number,
                "failing_count": failing_count,
                "checks": checks,
            }))
            .into_response()
        }
        Err(err) => github_error_response(err),
    }
}

async fn handle_pr_comments(
    State(state): State<GithubState>,
    AxumPath(number): AxumPath<u64>,
    Query(query): Query<CommentsQuery>,
) -> Response {
    let cwd = query.cwd.as_deref().map(Path::new);
    match state
        .client
        .pr_review_comments(query.repo.as_deref(), cwd, number)
        .await
    {
        Ok(comments) => Json(json!({
            "available": true,
            "pr_number": number,
            "comments": comments,
        }))
        .into_response(),
        Err(err) => github_error_response(err),
    }
}

async fn handle_pr_fix_prompt(
    State(state): State<GithubState>,
    AxumPath(number): AxumPath<u64>,
    Json(body): Json<FixPromptBody>,
) -> Response {
    let cwd = body.cwd.as_deref().map(Path::new);
    let mut sections = Vec::new();
    let mut failing_checks_count = 0usize;
    let mut comments_count = 0usize;

    if matches!(
        body.kind,
        FixPromptKind::FailingChecks | FixPromptKind::Both
    ) {
        match state
            .client
            .pr_checks(body.repo.as_deref(), cwd, number, body.include_logs)
            .await
        {
            Ok(checks) => {
                failing_checks_count = checks.iter().filter(|c| c.bucket.is_failure()).count();
                if failing_checks_count > 0 || body.kind == FixPromptKind::FailingChecks {
                    sections.push(format_failing_check_prompt(
                        number,
                        body.pr_title.as_deref(),
                        &checks,
                    ));
                }
            }
            Err(err) => return github_error_response(err),
        }
    }

    if matches!(
        body.kind,
        FixPromptKind::ReviewComments | FixPromptKind::Both
    ) {
        match state
            .client
            .pr_review_comments(body.repo.as_deref(), cwd, number)
            .await
        {
            Ok(mut comments) => {
                comments.retain(|comment| !comment.resolved);
                comments_count = comments.len();
                if comments_count > 0 || body.kind == FixPromptKind::ReviewComments {
                    sections.push(format_review_comment_prompt(
                        number,
                        body.pr_title.as_deref(),
                        &comments,
                    ));
                }
            }
            Err(err) => return github_error_response(err),
        }
    }

    let prompt = if sections.is_empty() {
        format!("No failing CI checks or review comments were found on PR #{number}.")
    } else {
        sections.join("\n\n")
    };

    Json(json!({
        "pr_number": number,
        "kind": body.kind,
        "failing_checks_count": failing_checks_count,
        "comments_count": comments_count,
        "prompt": prompt,
    }))
    .into_response()
}

fn github_error_response(err: GithubError) -> Response {
    let (status, available) = match &err {
        GithubError::GhNotInstalled => (StatusCode::SERVICE_UNAVAILABLE, false),
        GithubError::InvalidInput(_) => (StatusCode::BAD_REQUEST, true),
        GithubError::Timeout(_) => (StatusCode::GATEWAY_TIMEOUT, true),
        GithubError::CommandFailed(_) | GithubError::Parse(_) | GithubError::Io(_) => {
            (StatusCode::BAD_GATEWAY, true)
        }
    };
    (
        status,
        Json(json!({
            "available": available,
            "error": err.to_string(),
        })),
    )
        .into_response()
}

/// Validates a `owner/repo` slug strictly against option or path injection.
pub fn validate_repo(repo: &str) -> Result<String, GithubError> {
    let trimmed = repo.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(GithubError::InvalidInput(
            "repo must be in owner/name form (1..=128 chars)".into(),
        ));
    }
    let Some((owner, name)) = trimmed.split_once('/') else {
        return Err(GithubError::InvalidInput(
            "repo must be in owner/name form".into(),
        ));
    };
    if name.contains('/') || !is_owner(owner) || !is_repo_segment(name) {
        return Err(GithubError::InvalidInput(
            "repo contains invalid owner or repository characters".into(),
        ));
    }
    Ok(trimmed.to_owned())
}

fn is_owner(owner: &str) -> bool {
    is_repo_segment(owner) && !owner.starts_with('.')
}

/// A repository's name may start with a dot, as `.github` does.
fn is_repo_segment(segment: &str) -> bool {
    if segment.is_empty()
        || segment.starts_with('-')
        || segment.ends_with('.')
        || segment.contains("..")
    {
        return false;
    }
    segment
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn validate_opt_repo(repo: Option<&str>) -> Result<Option<String>, GithubError> {
    match repo.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => validate_repo(value).map(Some),
        None => Ok(None),
    }
}

fn validate_opt_cwd(cwd: Option<&Path>) -> Result<Option<PathBuf>, GithubError> {
    let Some(path) = cwd else {
        return Ok(None);
    };
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    if path.to_string_lossy().contains('\0') {
        return Err(GithubError::InvalidInput(
            "cwd must not contain NUL bytes".into(),
        ));
    }
    if !path.is_dir() {
        return Err(GithubError::InvalidInput(
            "cwd must point to an existing directory".into(),
        ));
    }
    Ok(Some(path.to_path_buf()))
}

fn validate_issue_state(state: &str) -> Result<&'static str, GithubError> {
    match state.trim().to_ascii_lowercase().as_str() {
        "open" => Ok("open"),
        "closed" => Ok("closed"),
        "all" => Ok("all"),
        _ => Err(GithubError::InvalidInput(
            "issue state must be one of open, closed, all".into(),
        )),
    }
}

fn validate_pr_state(state: &str) -> Result<&'static str, GithubError> {
    match state.trim().to_ascii_lowercase().as_str() {
        "open" => Ok("open"),
        "closed" => Ok("closed"),
        "merged" => Ok("merged"),
        "all" => Ok("all"),
        _ => Err(GithubError::InvalidInput(
            "pull request state must be one of open, closed, merged, all".into(),
        )),
    }
}

fn validate_opt_label(label: Option<&str>) -> Result<Option<String>, GithubError> {
    let Some(raw) = label.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.len() > 64 || raw.starts_with('-') || raw.chars().any(|ch| ch.is_control()) {
        return Err(GithubError::InvalidInput(
            "label must be <= 64 printable characters and not start with '-'".into(),
        ));
    }
    Ok(Some(raw.to_owned()))
}

fn validate_pr_number(number: u64) -> Result<(), GithubError> {
    if number == 0 {
        return Err(GithubError::InvalidInput(
            "pull request number must be positive".into(),
        ));
    }
    Ok(())
}

fn validate_run_id(run_id: &str) -> Result<(), GithubError> {
    if run_id.is_empty() || run_id.len() > 20 || !run_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(GithubError::InvalidInput("invalid workflow run id".into()));
    }
    Ok(())
}

fn validate_branch_name(branch: &str) -> Result<(), GithubError> {
    if branch.is_empty()
        || branch.len() > 128
        || branch.starts_with('-')
        || branch.contains("..")
        || branch
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(GithubError::InvalidInput("invalid base branch name".into()));
    }
    Ok(())
}

fn clamp_limit(limit: Option<u32>) -> u32 {
    limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT)
}

fn push_repo_flag(args: &mut Vec<String>, repo: Option<&str>) {
    if let Some(repo) = repo {
        args.push("--repo".into());
        args.push(repo.to_owned());
    }
}

fn command_error(out: &GhCommandOutput) -> GithubError {
    let detail = out.stderr.trim();
    if detail.is_empty() {
        GithubError::CommandFailed(format!("exited with status {:?}", out.status_code))
    } else {
        GithubError::CommandFailed(tail_utf8(detail, 512))
    }
}

fn parse_issue(value: &Value) -> Option<GithubIssue> {
    let number = value.get("number")?.as_u64()?;
    let title = value.get("title")?.as_str()?.to_owned();
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("OPEN")
        .to_owned();
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let author = value
        .get("author")
        .and_then(|a| a.get("login"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let labels = value
        .get("labels")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("name")
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                        .map(str::to_owned)
                })
                .collect()
        })
        .unwrap_or_default();
    let body = value
        .get("body")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let updated_at = value
        .get("updatedAt")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(GithubIssue {
        number,
        title,
        state,
        url,
        author,
        labels,
        body,
        updated_at,
    })
}

fn parse_pr(value: &Value) -> Option<GithubPullRequest> {
    let number = value.get("number")?.as_u64()?;
    let title = value.get("title")?.as_str()?.to_owned();
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("OPEN")
        .to_owned();
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let author = value
        .get("author")
        .and_then(|a| a.get("login"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let head_ref = value
        .get("headRefName")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let base_ref = value
        .get("baseRefName")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let is_draft = value
        .get("isDraft")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let review_decision = value
        .get("reviewDecision")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let updated_at = value
        .get("updatedAt")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(GithubPullRequest {
        number,
        title,
        state,
        url,
        author,
        head_ref,
        base_ref,
        is_draft,
        review_decision,
        updated_at,
    })
}

fn parse_check(value: &Value) -> Option<PrCheck> {
    let name = value.get("name")?.as_str()?.to_owned();
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN")
        .to_owned();
    let bucket = CheckStatus::from_gh(value.get("bucket").and_then(Value::as_str), &state);
    let workflow = value
        .get("workflow")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let link = value
        .get("link")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let run_id = link.as_deref().and_then(extract_actions_run_id);
    Some(PrCheck {
        name,
        state,
        bucket,
        workflow,
        link,
        run_id,
        log_tail: None,
    })
}

/// Where a pull request is.
#[derive(Debug, PartialEq, Eq)]
struct PrPlace {
    host: String,
    owner: String,
    name: String,
}

/// Reads `https://host/owner/name/pull/12`.
fn pr_place(url: &str) -> Option<PrPlace> {
    let mut parts = url.strip_prefix("https://")?.split('/');
    let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
    let is_host = !host.is_empty()
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    (is_host && is_owner(owner) && is_repo_segment(name)).then(|| PrPlace {
        host: host.to_owned(),
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

/// The comments of one thread, each with the thread's place in the code.
fn parse_review_thread(thread: &Value) -> Vec<PrReviewComment> {
    let flag = |key: &str| thread.get(key).and_then(Value::as_bool).unwrap_or(false);
    let path = thread.get("path").and_then(Value::as_str);
    // An outdated thread has no line in the code as it is now.
    let line = ["line", "originalLine"]
        .iter()
        .find_map(|key| thread.get(*key).and_then(Value::as_u64));
    thread
        .pointer("/comments/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(idx, item)| parse_review_entry(item, idx, false))
        .map(|comment| PrReviewComment {
            path: path.map(str::to_owned),
            line,
            resolved: flag("isResolved"),
            outdated: flag("isOutdated"),
            ..comment
        })
        .collect()
}

fn parse_review_entry(
    value: &Value,
    index: usize,
    is_review_summary: bool,
) -> Option<PrReviewComment> {
    let body = value.get("body").and_then(Value::as_str)?.trim();
    if body.is_empty() {
        return None;
    }
    let id = value
        .get("id")
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| {
            format!(
                "{}-{index}",
                if is_review_summary {
                    "review"
                } else {
                    "comment"
                }
            )
        });
    let author = value
        .get("author")
        .and_then(|a| a.get("login"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let path = value.get("path").and_then(Value::as_str).map(str::to_owned);
    let line = value.get("line").and_then(Value::as_u64);
    let url = value.get("url").and_then(Value::as_str).map(str::to_owned);
    let created_at = value
        .get("submittedAt")
        .or_else(|| value.get("createdAt"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(PrReviewComment {
        id,
        author,
        path,
        line,
        body: body.to_owned(),
        url,
        created_at,
        is_review_summary,
        resolved: false,
        outdated: false,
    })
}

/// Extracts a GitHub Actions workflow run id from a check URL like
/// `https://github.com/org/repo/actions/runs/123456789/job/987`.
pub fn extract_actions_run_id(link: &str) -> Option<String> {
    let marker = "/actions/runs/";
    let idx = link.find(marker)?;
    let rest = &link[idx + marker.len()..];
    let digits: String = rest.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    if validate_run_id(&digits).is_ok() {
        Some(digits)
    } else {
        None
    }
}

/// Returns the last `max_bytes` of `text` aligned on a valid UTF-8 boundary.
fn tail_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut start = text.len().saturating_sub(max_bytes);
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

/// Computes a Markdown backtick fence longer than any run of backticks inside `body`.
fn safe_fence(body: &str) -> String {
    let mut max_run = 0usize;
    let mut current = 0usize;
    for ch in body.chars() {
        if ch == '`' {
            current += 1;
            if current > max_run {
                max_run = current;
            }
        } else {
            current = 0;
        }
    }
    "`".repeat(max_run.max(2) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use std::sync::Mutex;
    use tower::ServiceExt;

    #[derive(Default)]
    struct MockGhRunner {
        seen: Mutex<Vec<GhInvocation>>,
        responses: Mutex<Vec<Result<GhCommandOutput, GithubError>>>,
    }

    impl MockGhRunner {
        fn with_responses(responses: Vec<Result<GhCommandOutput, GithubError>>) -> Arc<Self> {
            Arc::new(Self {
                seen: Mutex::new(Vec::new()),
                responses: Mutex::new(responses),
            })
        }

        fn recorded(&self) -> Vec<GhInvocation> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl GhRunner for MockGhRunner {
        fn run<'a>(
            &'a self,
            invocation: GhInvocation,
        ) -> Pin<Box<dyn Future<Output = Result<GhCommandOutput, GithubError>> + Send + 'a>>
        {
            self.seen.lock().unwrap().push(invocation);
            let next = {
                let mut queue = self.responses.lock().unwrap();
                if queue.is_empty() {
                    Err(GithubError::CommandFailed("unexpected mock call".into()))
                } else {
                    queue.remove(0)
                }
            };
            Box::pin(async move { next })
        }
    }

    fn ok_out(stdout: &str) -> Result<GhCommandOutput, GithubError> {
        Ok(GhCommandOutput {
            status_code: Some(0),
            stdout: stdout.into(),
            stderr: String::new(),
            stdout_truncated: false,
        })
    }

    #[test]
    fn validates_repo_branch_and_extracts_run_ids() {
        assert_eq!(
            validate_repo("morewebs/OpenRemote").unwrap(),
            "morewebs/OpenRemote"
        );
        assert!(validate_repo("--evil/repo").is_err());
        assert!(validate_repo("owner/..").is_err());
        assert!(validate_repo("owner/.").is_err());
        assert!(validate_repo("owner/.github").is_ok());
        assert!(validate_repo(".owner/app").is_err());
        assert!(validate_repo("owner/a/b").is_err());
        assert!(validate_repo("just-one-part").is_err());

        assert_eq!(
            extract_actions_run_id("https://github.com/org/repo/actions/runs/987654321/job/42"),
            Some("987654321".into())
        );
        assert_eq!(extract_actions_run_id("https://example.com/status"), None);
    }

    #[tokio::test]
    async fn lists_issues_prs_checks_and_fetches_bounded_failure_logs() {
        let issues_json = json!([{
            "number": 42,
            "title": "Fix dark theme",
            "state": "OPEN",
            "url": "https://github.com/morewebs/OpenRemote/issues/42",
            "author": {"login": "alice"},
            "labels": [{"name": "bug"}],
            "body": "Border looks off"
        }])
        .to_string();
        let checks_json = json!([
            {
                "name": "daemon-test",
                "state": "FAILURE",
                "bucket": "fail",
                "workflow": "CI",
                "link": "https://github.com/morewebs/OpenRemote/actions/runs/112233/job/9"
            },
            {
                "name": "fmt",
                "state": "SUCCESS",
                "bucket": "pass",
                "workflow": "CI",
                "link": "https://github.com/morewebs/OpenRemote/actions/runs/112233/job/10"
            }
        ])
        .to_string();
        let failed_log = format!("{}FINAL ERROR LINE: assertion failed", "x".repeat(600));

        let runner = MockGhRunner::with_responses(vec![
            ok_out(&issues_json),
            Ok(GhCommandOutput {
                status_code: Some(8),
                stdout: checks_json,
                stderr: String::new(),
                stdout_truncated: false,
            }),
            ok_out(&failed_log),
        ]);
        let client = GithubClient::new(runner.clone()).with_log_tail_bytes(300);

        let issues = client
            .list_issues(
                Some("morewebs/OpenRemote"),
                None,
                Some("open"),
                Some("bug"),
                Some(10),
            )
            .await
            .unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 42);
        assert_eq!(issues[0].labels, vec!["bug"]);

        let checks = client
            .pr_checks(Some("morewebs/OpenRemote"), None, 7, true)
            .await
            .unwrap();
        assert_eq!(checks.len(), 2);
        assert_eq!(checks[0].bucket, CheckStatus::Fail);
        let tail = checks[0].log_tail.as_deref().unwrap();
        assert!(tail.len() <= 300);
        assert!(tail.ends_with("FINAL ERROR LINE: assertion failed"));
        assert!(checks[1].log_tail.is_none());

        let prompt = format_failing_check_prompt(7, Some("Add snapshots"), &checks);
        assert!(prompt.contains("PR #7 (Add snapshots)"));
        assert!(prompt.contains("daemon-test"));
        assert!(prompt.contains("FINAL ERROR LINE"));

        // Ensure `--` separates positional PR and run ids from options.
        let calls = runner.recorded();
        assert!(calls[1].args.contains(&"--".to_string()));
        assert!(calls[2].args.contains(&"112233".to_string()));
    }

    fn threads_page(nodes: Value) -> String {
        json!({"data": {"repository": {"pullRequest": {"reviewThreads": {
            "pageInfo": {"hasNextPage": false, "endCursor": "x"},
            "nodes": nodes,
        }}}}})
        .to_string()
    }

    #[tokio::test]
    async fn reads_the_comments_on_lines_of_code_from_every_page() {
        let view = json!({
            "reviews": [{"id": "r", "author": {"login": "bob"}, "body": "Two things."}],
            "comments": [{"id": "g", "author": {"login": "eve"}, "body": "Nice."}],
            "url": "https://ghe.example.com/acme/app/pull/7"
        })
        .to_string();
        let thread = |path: &str, line: Value, resolved: bool, outdated: bool, bodies: &[&str]| {
            json!({
                "isResolved": resolved, "isOutdated": outdated,
                "path": path, "line": line, "originalLine": 9,
                "comments": {"nodes": bodies.iter().map(|body| json!({
                    "id": body, "body": body, "author": {"login": "carol"},
                })).collect::<Vec<_>>()}
            })
        };
        let first = threads_page(json!([thread(
            "a.rs",
            json!(3),
            false,
            false,
            &["one", "two"]
        )]));
        let second = threads_page(json!([
            thread("b.rs", Value::Null, false, true, &["three"]),
            thread("c.rs", json!(5), true, false, &["four"]),
        ]));
        let runner =
            MockGhRunner::with_responses(vec![ok_out(&view), ok_out(&format!("{first}{second}"))]);
        let client = GithubClient::new(runner.clone());

        let comments = client.pr_review_comments(None, None, 7).await.unwrap();
        let seen: Vec<_> = comments
            .iter()
            .map(|c| (c.path.as_deref(), c.line, c.resolved, c.outdated, &*c.body))
            .collect();
        assert_eq!(
            seen,
            [
                (Some("a.rs"), Some(3), false, false, "one"),
                (Some("a.rs"), Some(3), false, false, "two"),
                (Some("b.rs"), Some(9), false, true, "three"),
                (Some("c.rs"), Some(5), true, false, "four"),
                (None, None, false, false, "Two things."),
                (None, None, false, false, "Nice."),
            ]
        );
        // Asked where the pull request is, not where gh is signed in first.
        let asked = &runner.recorded()[1].args;
        for word in ["ghe.example.com", "owner=acme", "name=app", "number=7"] {
            assert!(asked.iter().any(|arg| arg == word), "{word}");
        }
    }

    #[test]
    fn a_pull_requests_address_is_read_only_when_it_is_one() {
        assert!(pr_place("https://github.com/acme/app/pull/7").is_some());
        assert!(pr_place("https://github.com/acme/.github/pull/7").is_some());
        for bad in [
            "http://github.com/a/b/pull/1",
            "https:///a/b",
            "https://-x/a/b",
            "https://h/--a/b",
            "https://h/a",
        ] {
            assert_eq!(pr_place(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn create_pr_passes_body_via_stdin_and_rejects_flag_title() {
        let runner = MockGhRunner::with_responses(vec![ok_out(
            "https://github.com/morewebs/OpenRemote/pull/99\n",
        )]);
        let client = GithubClient::new(runner.clone());

        assert!(
            client
                .create_pr_with_stdin_body(None, None, "--inject", "body", None, false)
                .await
                .is_err()
        );

        let url = client
            .create_pr_with_stdin_body(
                Some("morewebs/OpenRemote"),
                None,
                "Add GitHub panel",
                "Detailed body with ```code``` and --flags",
                Some("main"),
                true,
            )
            .await
            .unwrap();
        assert_eq!(url, "https://github.com/morewebs/OpenRemote/pull/99");
        let calls = runner.recorded();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].args.contains(&"--body-file".to_string()));
        assert!(calls[0].args.contains(&"-".to_string()));
        assert_eq!(
            calls[0].stdin.as_deref(),
            Some("Detailed body with ```code``` and --flags")
        );
    }

    #[tokio::test]
    async fn router_serves_github_endpoints_and_maps_missing_gh_to_503() {
        let checks_json = json!([{
            "name": "clippy",
            "state": "FAILURE",
            "bucket": "fail",
            "workflow": "Rust",
            "link": ""
        }])
        .to_string();
        let reviews_json = json!({
            "reviews": [{
                "id": "rev_1",
                "author": {"login": "bob"},
                "body": "Please avoid cloning inside the hot loop."
            }],
            "comments": [],
            "url": "https://github.com/morewebs/OpenRemote/pull/12"
        })
        .to_string();
        let threads_json = threads_page(json!([
            {
                "isResolved": false, "isOutdated": false,
                "path": "src/main.rs", "line": 42, "originalLine": 40,
                "comments": {"nodes": [{
                    "id": "c_2",
                    "author": {"login": "carol"},
                    "body": "Use ```rust\n&str\n``` here."
                }]}
            },
            {
                "isResolved": true, "isOutdated": false,
                "path": "src/done.rs", "line": 1, "originalLine": 1,
                "comments": {"nodes": [{"id": "c_3", "body": "Already dealt with."}]}
            }
        ]));

        let runner = MockGhRunner::with_responses(vec![
            ok_out(&checks_json),
            ok_out(&reviews_json),
            ok_out(&threads_json),
            Err(GithubError::GhNotInstalled),
        ]);
        let app = router(GithubState::new(GithubClient::new(runner)));

        let req = Request::builder()
            .method("POST")
            .uri("/github/prs/12/fix-prompt")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"repo": "morewebs/OpenRemote", "kind": "both", "include_logs": false})
                    .to_string(),
            ))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(payload["failing_checks_count"], 1);
        assert_eq!(payload["comments_count"], 2);
        let prompt = payload["prompt"].as_str().unwrap();
        assert!(prompt.contains("clippy"));
        assert!(prompt.contains("src/main.rs:L42"));
        assert!(prompt.contains("````markdown"));
        assert!(!prompt.contains("Already dealt with"), "resolved is done");

        // Next call simulates `gh` not installed -> 503 with available: false.
        let req2 = Request::builder()
            .uri("/github/issues?repo=morewebs/OpenRemote")
            .body(Body::empty())
            .unwrap();
        let res2 = app.oneshot(req2).await.unwrap();
        assert_eq!(res2.status(), StatusCode::SERVICE_UNAVAILABLE);
        let bytes2 = axum::body::to_bytes(res2.into_body(), 64 * 1024)
            .await
            .unwrap();
        let payload2: Value = serde_json::from_slice(&bytes2).unwrap();
        assert_eq!(payload2["available"], false);
    }

    #[test]
    fn draft_commit_and_pr_prompt_uses_safe_fence() {
        let prompt = draft_commit_and_pr_prompt(&CommitPrDraftInput {
            branch: Some("feat/checks".into()),
            base_branch: Some("main".into()),
            status_summary: Some("M src/lib.rs".into()),
            diff_excerpt: "+```rust\n+fn f() {}\n+```".into(),
            linked_issue: Some(15),
        });
        assert!(prompt.contains("`feat/checks`"));
        assert!(prompt.contains("`#15`"));
        assert!(prompt.contains("````diff"));
    }
}
