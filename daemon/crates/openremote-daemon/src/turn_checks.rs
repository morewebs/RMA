//! Automatic post-turn verification checks, automation preflight script gates,
//! reviewer chaining, and local security/leaked-key scanning.
//!
//! All subprocess execution is strictly bounded by timeout and sliding tail
//! buffers so noisy test suites or hung scripts cannot exhaust memory or block
//! the supervisor. The leaked-key scanner never echoes matched secret values in
//! its findings.

use std::collections::VecDeque;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::process::Stdio;
use std::time::{Duration, Instant};

use openremote_core::TurnOutcome;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

/// Default timeout for a post-turn verification command (2 minutes).
pub const DEFAULT_TURN_CHECK_TIMEOUT_MS: u64 = 120_000;

/// Default timeout for a lightweight automation preflight script (30 seconds).
pub const DEFAULT_PREFLIGHT_TIMEOUT_MS: u64 = 30_000;

/// Default maximum bytes kept from the tail of stdout/stderr (8 KiB).
pub const DEFAULT_OUTPUT_TAIL_BYTES: usize = 8 * 1024;

/// Maximum length of a configured shell command string.
pub const MAX_COMMAND_LEN: usize = 4_096;

/// Hard upper bound on reviewer chain hops to prevent runaway automation loops.
pub const MAX_CHAIN_HOPS: usize = 5;

/// Errors produced by `turn_checks`.
#[derive(Debug, thiserror::Error)]
pub enum TurnCheckError {
    #[error("invalid check configuration: {0}")]
    InvalidConfig(String),
    #[error("command execution failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Result of running one shell command through a `ShellRunner`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellOutput {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub duration_ms: u64,
}

/// Abstraction over shell command execution for deterministic tests.
pub trait ShellRunner: Send + Sync {
    fn run<'a>(
        &'a self,
        command: &'a str,
        cwd: &'a Path,
        timeout: Duration,
        max_tail_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<ShellOutput, TurnCheckError>> + Send + 'a>>;
}

/// Real OS shell runner (`cmd.exe /D /S /C` on Windows, `/bin/sh -c` on Unix).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemShellRunner;

impl ShellRunner for SystemShellRunner {
    fn run<'a>(
        &'a self,
        command: &'a str,
        cwd: &'a Path,
        timeout: Duration,
        max_tail_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<ShellOutput, TurnCheckError>> + Send + 'a>> {
        let command = command.to_owned();
        let cwd = cwd.to_path_buf();
        Box::pin(async move {
            let started = Instant::now();
            let mut cmd = build_shell_command(&command);
            cmd.current_dir(&cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            cmd.creation_flags(openremote_harness::creation_flags());

            let mut child = cmd.spawn()?;
            let stdout_pipe = child.stdout.take();
            let stderr_pipe = child.stderr.take();

            let stdout_task = tokio::spawn(async move {
                match stdout_pipe {
                    Some(pipe) => read_tail_bytes(pipe, max_tail_bytes).await,
                    None => Ok(Vec::new()),
                }
            });
            let stderr_task = tokio::spawn(async move {
                match stderr_pipe {
                    Some(pipe) => read_tail_bytes(pipe, max_tail_bytes).await,
                    None => Ok(Vec::new()),
                }
            });

            let (exit_code, timed_out) = match tokio::time::timeout(timeout, child.wait()).await {
                Ok(Ok(status)) => (status.code(), false),
                Ok(Err(err)) => {
                    openremote_harness::kill_tree(&mut child).await;
                    let _ = child.wait().await;
                    stdout_task.abort();
                    stderr_task.abort();
                    return Err(TurnCheckError::Io(err));
                }
                Err(_) => {
                    openremote_harness::kill_tree(&mut child).await;
                    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                    (None, true)
                }
            };

            let stdout_bytes = match stdout_task.await {
                Ok(Ok(bytes)) => bytes,
                _ => Vec::new(),
            };
            let stderr_bytes = match stderr_task.await {
                Ok(Ok(bytes)) => bytes,
                _ => Vec::new(),
            };

            let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            Ok(ShellOutput {
                exit_code,
                timed_out,
                stdout_tail: String::from_utf8_lossy(&stdout_bytes).into_owned(),
                stderr_tail: String::from_utf8_lossy(&stderr_bytes).into_owned(),
                duration_ms,
            })
        })
    }
}

fn build_shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        let mut cmd = Command::new(cmd_exe_path());
        cmd.arg("/D").arg("/S").arg("/C").arg(command);
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(command);
        cmd
    }
}

#[cfg(windows)]
fn cmd_exe_path() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    root.join("System32").join("cmd.exe")
}

/// Drains `reader` completely while keeping only the final `max_tail_bytes`.
async fn read_tail_bytes(
    mut reader: impl AsyncRead + Unpin,
    max_tail_bytes: usize,
) -> std::io::Result<Vec<u8>> {
    let cap = max_tail_bytes.max(1);
    let mut ring: VecDeque<u8> = VecDeque::with_capacity(cap.min(64 * 1024));
    let mut chunk = [0u8; 4096];
    loop {
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        if n >= cap {
            ring.clear();
            ring.extend(&chunk[n - cap..n]);
        } else {
            let overflow = ring.len().saturating_add(n).saturating_sub(cap);
            for _ in 0..overflow {
                let _ = ring.pop_front();
            }
            ring.extend(&chunk[..n]);
        }
    }
    Ok(ring.into_iter().collect())
}

/// Per-project configuration for automatic post-turn verification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCheckConfig {
    #[serde(default)]
    pub enabled: bool,
    pub command: String,
    #[serde(default = "default_turn_check_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_output_tail_bytes")]
    pub max_output_tail_bytes: usize,
    #[serde(default)]
    pub auto_queue_fix: bool,
}

fn default_turn_check_timeout_ms() -> u64 {
    DEFAULT_TURN_CHECK_TIMEOUT_MS
}

fn default_output_tail_bytes() -> usize {
    DEFAULT_OUTPUT_TAIL_BYTES
}

impl TurnCheckConfig {
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            enabled: true,
            command: command.into(),
            timeout_ms: DEFAULT_TURN_CHECK_TIMEOUT_MS,
            max_output_tail_bytes: DEFAULT_OUTPUT_TAIL_BYTES,
            auto_queue_fix: false,
        }
    }
}

/// Context from a completed turn used to decide whether a turn check should run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnSummary {
    pub had_file_edits: bool,
    pub outcome: TurnOutcome,
    pub touched_files: Vec<String>,
}

/// Outcome of evaluating a post-turn verification check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnCheckStatus {
    Skipped,
    Passed,
    Failed,
    TimedOut,
}

/// Detailed result from `run_turn_check`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCheckResult {
    pub status: TurnCheckStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_prompt: Option<String>,
    pub reason: String,
}

/// Runs a project's configured verification command after a clean turn that
/// edited files. On failure or timeout, builds an editable fix prompt carrying
/// the bounded error tail.
pub async fn run_turn_check(
    runner: &dyn ShellRunner,
    config: &TurnCheckConfig,
    cwd: &Path,
    turn: &TurnSummary,
) -> Result<TurnCheckResult, TurnCheckError> {
    if !config.enabled {
        return Ok(skipped_check("post-turn verification is disabled"));
    }
    let command = config.command.trim();
    if command.is_empty() {
        return Ok(skipped_check("no verification command configured"));
    }
    validate_command_string(command)?;
    if turn.outcome != TurnOutcome::Completed {
        return Ok(skipped_check(
            "turn did not complete cleanly; skipping verification",
        ));
    }
    if !turn.had_file_edits {
        return Ok(skipped_check(
            "turn produced no file edits; skipping verification",
        ));
    }
    if !cwd.is_dir() {
        return Err(TurnCheckError::InvalidConfig(
            "working directory does not exist".into(),
        ));
    }

    let timeout = Duration::from_millis(config.timeout_ms.max(100));
    let tail_cap = config.max_output_tail_bytes.clamp(256, 64 * 1024);
    let out = runner.run(command, cwd, timeout, tail_cap).await?;

    if out.timed_out {
        let fix_prompt =
            build_turn_check_fix_prompt(command, None, true, &out, &turn.touched_files);
        return Ok(TurnCheckResult {
            status: TurnCheckStatus::TimedOut,
            exit_code: None,
            stdout_tail: out.stdout_tail,
            stderr_tail: out.stderr_tail,
            duration_ms: out.duration_ms,
            fix_prompt: Some(fix_prompt),
            reason: format!(
                "verification command timed out after {}ms",
                config.timeout_ms
            ),
        });
    }

    if out.exit_code == Some(0) {
        return Ok(TurnCheckResult {
            status: TurnCheckStatus::Passed,
            exit_code: Some(0),
            stdout_tail: out.stdout_tail,
            stderr_tail: out.stderr_tail,
            duration_ms: out.duration_ms,
            fix_prompt: None,
            reason: "verification command passed".into(),
        });
    }

    let fix_prompt =
        build_turn_check_fix_prompt(command, out.exit_code, false, &out, &turn.touched_files);
    Ok(TurnCheckResult {
        status: TurnCheckStatus::Failed,
        exit_code: out.exit_code,
        stdout_tail: out.stdout_tail,
        stderr_tail: out.stderr_tail,
        duration_ms: out.duration_ms,
        fix_prompt: Some(fix_prompt),
        reason: format!("verification command exited with {:?}", out.exit_code),
    })
}

fn skipped_check(reason: &str) -> TurnCheckResult {
    TurnCheckResult {
        status: TurnCheckStatus::Skipped,
        exit_code: None,
        stdout_tail: String::new(),
        stderr_tail: String::new(),
        duration_ms: 0,
        fix_prompt: None,
        reason: reason.to_owned(),
    }
}

fn build_turn_check_fix_prompt(
    command: &str,
    exit_code: Option<i32>,
    timed_out: bool,
    out: &ShellOutput,
    touched_files: &[String],
) -> String {
    let mut prompt = if timed_out {
        format!(
            "The automatic post-turn check `{command}` timed out after your edits. Investigate and fix the hang or failure:\n"
        )
    } else {
        format!(
            "The automatic post-turn check `{command}` failed (exit code {:?}) after your edits. Fix the failure and keep the change minimal:\n",
            exit_code
        )
    };
    if !touched_files.is_empty() {
        prompt.push_str("\nTouched files:\n");
        for path in touched_files.iter().take(20) {
            prompt.push_str(&format!("- `{path}`\n"));
        }
    }
    let stderr = out.stderr_tail.trim();
    if !stderr.is_empty() {
        let fence = safe_fence(stderr);
        prompt.push_str(&format!("\nStderr tail:\n{fence}text\n{stderr}\n{fence}\n"));
    }
    let stdout = out.stdout_tail.trim();
    if !stdout.is_empty() && stderr.is_empty() {
        let fence = safe_fence(stdout);
        prompt.push_str(&format!("\nStdout tail:\n{fence}text\n{stdout}\n{fence}\n"));
    }
    prompt
}

/// Condition under which a preflight script triggers an App automation run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreflightTrigger {
    NonZeroExit,
    NonEmptyStdout,
    #[default]
    NonZeroOrStdout,
}

/// Cheap shell gate evaluated before spending tokens on an automation rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightGate {
    pub command: String,
    #[serde(default)]
    pub trigger: PreflightTrigger,
    #[serde(default = "default_preflight_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_output_tail_bytes")]
    pub max_output_tail_bytes: usize,
}

fn default_preflight_timeout_ms() -> u64 {
    DEFAULT_PREFLIGHT_TIMEOUT_MS
}

impl PreflightGate {
    pub fn new(command: impl Into<String>, trigger: PreflightTrigger) -> Self {
        Self {
            command: command.into(),
            trigger,
            timeout_ms: DEFAULT_PREFLIGHT_TIMEOUT_MS,
            max_output_tail_bytes: DEFAULT_OUTPUT_TAIL_BYTES,
        }
    }
}

/// Verdict returned by `evaluate_preflight`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightDecision {
    pub invoke_app: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub reason: String,
}

/// Runs `gate.command` and decides whether the automation should invoke an App.
/// A timed-out preflight never invokes the App blindly.
pub async fn evaluate_preflight(
    runner: &dyn ShellRunner,
    gate: &PreflightGate,
    cwd: &Path,
) -> Result<PreflightDecision, TurnCheckError> {
    let command = gate.command.trim();
    if command.is_empty() {
        return Err(TurnCheckError::InvalidConfig(
            "preflight command must not be empty".into(),
        ));
    }
    validate_command_string(command)?;
    if !cwd.is_dir() {
        return Err(TurnCheckError::InvalidConfig(
            "working directory does not exist".into(),
        ));
    }

    let timeout = Duration::from_millis(gate.timeout_ms.max(100));
    let tail_cap = gate.max_output_tail_bytes.clamp(256, 64 * 1024);
    let out = runner.run(command, cwd, timeout, tail_cap).await?;

    if out.timed_out {
        return Ok(PreflightDecision {
            invoke_app: false,
            exit_code: None,
            timed_out: true,
            stdout_tail: out.stdout_tail,
            stderr_tail: out.stderr_tail,
            reason: "preflight script timed out; App invocation skipped".into(),
        });
    }

    let non_zero = out.exit_code != Some(0);
    let non_empty_stdout = !out.stdout_tail.trim().is_empty();
    let invoke_app = match gate.trigger {
        PreflightTrigger::NonZeroExit => non_zero,
        PreflightTrigger::NonEmptyStdout => non_empty_stdout,
        PreflightTrigger::NonZeroOrStdout => non_zero || non_empty_stdout,
    };

    let reason = if invoke_app {
        if non_zero {
            format!(
                "preflight exited non-zero ({:?}); invoking App",
                out.exit_code
            )
        } else {
            "preflight produced stdout output; invoking App".into()
        }
    } else {
        "preflight gate passed cleanly; App invocation skipped".into()
    };

    Ok(PreflightDecision {
        invoke_app,
        exit_code: out.exit_code,
        timed_out: false,
        stdout_tail: out.stdout_tail,
        stderr_tail: out.stderr_tail,
        reason,
    })
}

/// Condition controlling when a chained automation rule fires next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainCondition {
    #[default]
    OnSuccess,
    OnFailure,
    Always,
}

/// Chaining link attached to an automation rule (for example a reviewer pass
/// triggered once a code-change rule succeeds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainStep {
    pub rule_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_success_chain_rule_id: Option<String>,
    #[serde(default)]
    pub condition: ChainCondition,
}

/// Resolution of the next rule in an automation chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ChainResolution {
    Next { rule_id: String, next_hop: usize },
    Complete,
    StoppedCycle { repeated_rule_id: String },
    StoppedHopLimit { max_hops: usize },
}

/// Resolves the next rule in a reviewer chain with cycle and hop-limit guards.
pub fn resolve_chain_next(
    current: &ChainStep,
    succeeded: bool,
    visited: &[String],
    max_hops: usize,
) -> ChainResolution {
    let should_chain = match current.condition {
        ChainCondition::OnSuccess => succeeded,
        ChainCondition::OnFailure => !succeeded,
        ChainCondition::Always => true,
    };
    if !should_chain {
        return ChainResolution::Complete;
    }

    let Some(next_id) = current
        .on_success_chain_rule_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return ChainResolution::Complete;
    };

    if next_id == current.rule_id || visited.iter().any(|seen| seen == next_id) {
        return ChainResolution::StoppedCycle {
            repeated_rule_id: next_id.to_owned(),
        };
    }

    let cap = max_hops.clamp(1, MAX_CHAIN_HOPS);
    let next_hop = visited.len();
    if next_hop >= cap {
        return ChainResolution::StoppedHopLimit { max_hops: cap };
    }

    ChainResolution::Next {
        rule_id: next_id.to_owned(),
        next_hop,
    }
}

/// Built-in automation template descriptor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AutomationPresetTemplate {
    pub id: &'static str,
    pub title: &'static str,
    pub priority: &'static str,
    pub summary: &'static str,
    pub prompt: &'static str,
    pub recommended_preflight: &'static str,
    pub tags: &'static [&'static str],
}

/// Curated preset for scanning recent repository changes for leaked secrets
/// and vulnerable dependencies.
pub fn security_leaked_key_scan_preset() -> AutomationPresetTemplate {
    AutomationPresetTemplate {
        id: "security-leaked-key-scan",
        title: "Security and leaked-key scan",
        priority: "Essential",
        summary: "Inspect recent commits and uncommitted diffs for accidentally committed API keys, private keys, and high-severity dependency advisories.",
        prompt: "Review recent repository changes for accidentally committed credentials, private keys, insecure defaults, and dependency advisories. Never repeat raw secret values in your reply; cite only file paths, line numbers, and concrete remediation steps.",
        recommended_preflight: "git status --porcelain",
        tags: &["security", "secrets", "audit"],
    }
}

/// One secret-like finding reported by `scan_diff_for_leaked_keys`.
/// Never contains the raw matched secret string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakedKeyFinding {
    pub rule_id: &'static str,
    pub description: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    pub line_number: usize,
    pub redacted_hint: String,
}

/// Scans a unified diff (or plain text snippet) for high-confidence leaked key
/// patterns on added lines without echoing any matched secret bytes.
pub fn scan_diff_for_leaked_keys(diff: &str) -> Vec<LeakedKeyFinding> {
    let mut findings = Vec::new();
    let mut current_file: Option<String> = None;
    let mut is_unified_diff = false;

    for (idx, raw_line) in diff.lines().enumerate() {
        let line_number = idx + 1;
        if let Some(rest) = raw_line.strip_prefix("+++ ") {
            is_unified_diff = true;
            let trimmed = rest.trim();
            if trimmed == "/dev/null" {
                current_file = None;
            } else {
                current_file = Some(trimmed.strip_prefix("b/").unwrap_or(trimmed).to_owned());
            }
            continue;
        }
        if raw_line.starts_with("--- ") || raw_line.starts_with("diff --git ") {
            is_unified_diff = true;
            continue;
        }
        if is_unified_diff && raw_line.starts_with('-') {
            // Removing a secret in a diff is remediation, not a new leak.
            continue;
        }
        let line = if is_unified_diff {
            match raw_line.strip_prefix('+') {
                Some(added) => added,
                None => continue,
            }
        } else {
            raw_line
        };

        scan_line_for_secrets(line, line_number, current_file.as_deref(), &mut findings);
    }

    findings
}

fn scan_line_for_secrets(
    line: &str,
    line_number: usize,
    file_path: Option<&str>,
    out: &mut Vec<LeakedKeyFinding>,
) {
    const PEM_MARKERS: [&str; 5] = [
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN PGP PRIVATE KEY BLOCK-----",
    ];
    for marker in PEM_MARKERS {
        if line.contains(marker) {
            out.push(LeakedKeyFinding {
                rule_id: "private_key_block",
                description: "PEM or PGP private key header detected",
                file_path: file_path.map(str::to_owned),
                line_number,
                redacted_hint: format!("redacted private key header ({} chars)", marker.len()),
            });
            return;
        }
    }

    if let Some(len) = find_aws_access_key(line) {
        out.push(LeakedKeyFinding {
            rule_id: "aws_access_key",
            description: "AWS access key identifier detected",
            file_path: file_path.map(str::to_owned),
            line_number,
            redacted_hint: format!("redacted token ({len} chars)"),
        });
    }
    if let Some(len) =
        find_prefixed_token(line, &["ghp_", "gho_", "ghu_", "ghs_", "github_pat_"], 20)
    {
        out.push(LeakedKeyFinding {
            rule_id: "github_token",
            description: "GitHub personal or app access token detected",
            file_path: file_path.map(str::to_owned),
            line_number,
            redacted_hint: format!("redacted token ({len} chars)"),
        });
    }
    if let Some(len) = find_prefixed_token(
        line,
        &["sk-ant-", "sk-proj-", "sk_live_", "rk_live_", "sk-"],
        20,
    ) {
        out.push(LeakedKeyFinding {
            rule_id: "provider_secret_key",
            description: "Provider live API secret key detected",
            file_path: file_path.map(str::to_owned),
            line_number,
            redacted_hint: format!("redacted key ({len} chars)"),
        });
    }
    if let Some(len) = find_prefixed_token(line, &["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"], 16)
    {
        out.push(LeakedKeyFinding {
            rule_id: "slack_token",
            description: "Slack API token detected",
            file_path: file_path.map(str::to_owned),
            line_number,
            redacted_hint: format!("redacted token ({len} chars)"),
        });
    }
    if let Some(len) = find_google_api_key(line) {
        out.push(LeakedKeyFinding {
            rule_id: "google_api_key",
            description: "Google API key detected",
            file_path: file_path.map(str::to_owned),
            line_number,
            redacted_hint: format!("redacted key ({len} chars)"),
        });
    }
    if out.last().map(|f| f.line_number) != Some(line_number) {
        if let Some(len) = find_suspicious_secret_assignment(line) {
            out.push(LeakedKeyFinding {
                rule_id: "secret_assignment",
                description: "Hardcoded secret or credential assignment detected",
                file_path: file_path.map(str::to_owned),
                line_number,
                redacted_hint: format!("redacted value ({len} chars)"),
            });
        }
    }
}

fn find_aws_access_key(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    for prefix in [b"AKIA", b"ASIA"] {
        let mut idx = 0;
        while idx + 20 <= bytes.len() {
            if &bytes[idx..idx + 4] == prefix
                && (idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric())
                && bytes[idx + 4..idx + 20]
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && (idx + 20 == bytes.len() || !bytes[idx + 20].is_ascii_alphanumeric())
            {
                return Some(20);
            }
            idx += 1;
        }
    }
    None
}

fn find_google_api_key(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut idx = 0;
    while idx + 39 <= bytes.len() {
        if &bytes[idx..idx + 4] == b"AIza"
            && (idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric())
            && bytes[idx + 4..idx + 39]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
        {
            return Some(39);
        }
        idx += 1;
    }
    None
}

fn find_prefixed_token(line: &str, prefixes: &[&str], min_tail: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    for prefix in prefixes {
        let mut offset = 0usize;
        while let Some(rel) = line[offset..].find(prefix) {
            let pos = offset + rel;
            let boundary_ok =
                pos == 0 || !(bytes[pos - 1].is_ascii_alphanumeric() || bytes[pos - 1] == b'_');
            if boundary_ok {
                let after_prefix = &line[pos + prefix.len()..];
                let tail_len = after_prefix
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    .count();
                if tail_len >= min_tail {
                    let candidate = &after_prefix[..tail_len];
                    if !looks_like_placeholder(candidate) {
                        return Some(prefix.len() + tail_len);
                    }
                }
            }
            offset = pos + prefix.len();
        }
    }
    None
}

fn find_suspicious_secret_assignment(line: &str) -> Option<usize> {
    let upper = line.to_ascii_uppercase();
    const NAMES: [&str; 5] = [
        "API_KEY",
        "SECRET_KEY",
        "PRIVATE_KEY",
        "ACCESS_TOKEN",
        "CLIENT_SECRET",
    ];
    let has_name = NAMES.iter().any(|name| upper.contains(name));
    if !has_name {
        return None;
    }
    let sep = line.find('=').or_else(|| line.find(':'))?;
    let rhs = line[sep + 1..]
        .trim()
        .trim_end_matches([',', ';'])
        .trim_matches(['"', '\'']);
    if rhs.len() < 16 || rhs.contains(char::is_whitespace) || rhs.starts_with('$') {
        return None;
    }
    if looks_like_placeholder(rhs) {
        return None;
    }
    let has_alpha = rhs.bytes().any(|b| b.is_ascii_alphabetic());
    let has_digit = rhs.bytes().any(|b| b.is_ascii_digit());
    (has_alpha && has_digit).then_some(rhs.len())
}

fn looks_like_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("example")
        || lower.contains("dummy")
        || lower.contains("placeholder")
        || lower.contains("changeme")
        || lower.contains("your_")
        || lower.contains("test_key")
        || lower.contains("xxxx")
        || lower.starts_with('<')
    {
        return true;
    }
    let mut chars = value.bytes();
    if let Some(first) = chars.next() {
        if chars.all(|b| b == first) {
            return true;
        }
    }
    false
}

fn validate_command_string(command: &str) -> Result<(), TurnCheckError> {
    if command.len() > MAX_COMMAND_LEN {
        return Err(TurnCheckError::InvalidConfig(
            "command exceeds 4096 characters".into(),
        ));
    }
    if command.contains('\0') {
        return Err(TurnCheckError::InvalidConfig(
            "command must not contain NUL bytes".into(),
        ));
    }
    Ok(())
}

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
    use std::sync::Mutex;
    use tempfile::tempdir;

    struct MockShellRunner {
        calls: Mutex<Vec<String>>,
        output: ShellOutput,
    }

    impl MockShellRunner {
        fn returning(output: ShellOutput) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                output,
            }
        }

        fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    impl ShellRunner for MockShellRunner {
        fn run<'a>(
            &'a self,
            command: &'a str,
            _cwd: &'a Path,
            _timeout: Duration,
            _max_tail_bytes: usize,
        ) -> Pin<Box<dyn Future<Output = Result<ShellOutput, TurnCheckError>> + Send + 'a>>
        {
            self.calls.lock().unwrap().push(command.to_owned());
            let out = self.output.clone();
            Box::pin(async move { Ok(out) })
        }
    }

    #[tokio::test]
    async fn turn_check_skips_when_no_edits_or_aborted_and_builds_fix_prompt_on_failure() {
        let dir = tempdir().unwrap();
        let runner = MockShellRunner::returning(ShellOutput {
            exit_code: Some(101),
            timed_out: false,
            stdout_tail: String::new(),
            stderr_tail: "error[E0308]: mismatched types".into(),
            duration_ms: 420,
        });
        let cfg = TurnCheckConfig::new("cargo check");

        let no_edits = run_turn_check(
            &runner,
            &cfg,
            dir.path(),
            &TurnSummary {
                had_file_edits: false,
                outcome: TurnOutcome::Completed,
                touched_files: vec![],
            },
        )
        .await
        .unwrap();
        assert_eq!(no_edits.status, TurnCheckStatus::Skipped);
        assert_eq!(runner.call_count(), 0);

        let interrupted = run_turn_check(
            &runner,
            &cfg,
            dir.path(),
            &TurnSummary {
                had_file_edits: true,
                outcome: TurnOutcome::Interrupted,
                touched_files: vec!["src/lib.rs".into()],
            },
        )
        .await
        .unwrap();
        assert_eq!(interrupted.status, TurnCheckStatus::Skipped);
        assert_eq!(runner.call_count(), 0);

        let failed = run_turn_check(
            &runner,
            &cfg,
            dir.path(),
            &TurnSummary {
                had_file_edits: true,
                outcome: TurnOutcome::Completed,
                touched_files: vec!["src/lib.rs".into()],
            },
        )
        .await
        .unwrap();
        assert_eq!(failed.status, TurnCheckStatus::Failed);
        assert_eq!(failed.exit_code, Some(101));
        let prompt = failed.fix_prompt.unwrap();
        assert!(prompt.contains("cargo check"));
        assert!(prompt.contains("mismatched types"));
        assert!(prompt.contains("src/lib.rs"));
    }

    #[tokio::test]
    async fn preflight_gate_saves_tokens_when_quiet_and_invokes_on_signal() {
        let dir = tempdir().unwrap();

        let quiet_runner = MockShellRunner::returning(ShellOutput {
            exit_code: Some(0),
            timed_out: false,
            stdout_tail: "   \n".into(),
            stderr_tail: String::new(),
            duration_ms: 12,
        });
        let gate = PreflightGate::new("git status --porcelain", PreflightTrigger::NonZeroOrStdout);
        let skip = evaluate_preflight(&quiet_runner, &gate, dir.path())
            .await
            .unwrap();
        assert!(!skip.invoke_app);

        let noisy_runner = MockShellRunner::returning(ShellOutput {
            exit_code: Some(0),
            timed_out: false,
            stdout_tail: " M src/app.rs\n".into(),
            stderr_tail: String::new(),
            duration_ms: 15,
        });
        let trigger_stdout = evaluate_preflight(&noisy_runner, &gate, dir.path())
            .await
            .unwrap();
        assert!(trigger_stdout.invoke_app);

        let exit_only_gate = PreflightGate::new("cargo test", PreflightTrigger::NonZeroExit);
        let exit_only_skip = evaluate_preflight(&noisy_runner, &exit_only_gate, dir.path())
            .await
            .unwrap();
        assert!(!exit_only_skip.invoke_app);

        let timed_out_runner = MockShellRunner::returning(ShellOutput {
            exit_code: None,
            timed_out: true,
            stdout_tail: String::new(),
            stderr_tail: String::new(),
            duration_ms: 30_000,
        });
        let timeout_res = evaluate_preflight(&timed_out_runner, &gate, dir.path())
            .await
            .unwrap();
        assert!(!timeout_res.invoke_app);
        assert!(timeout_res.timed_out);
    }

    #[tokio::test]
    async fn system_shell_runner_captures_tail_for_real_command() {
        let dir = tempdir().unwrap();
        let runner = SystemShellRunner;
        let out = runner
            .run(
                "echo hello-check",
                dir.path(),
                Duration::from_secs(10),
                1024,
            )
            .await
            .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(!out.timed_out);
        assert!(out.stdout_tail.contains("hello-check"));
    }

    #[test]
    fn reviewer_chaining_detects_cycles_and_enforces_hop_limit() {
        let step = ChainStep {
            rule_id: "build".into(),
            on_success_chain_rule_id: Some("review".into()),
            condition: ChainCondition::OnSuccess,
        };
        assert_eq!(
            resolve_chain_next(&step, false, &["build".into()], 3),
            ChainResolution::Complete
        );
        assert_eq!(
            resolve_chain_next(&step, true, &["build".into()], 3),
            ChainResolution::Next {
                rule_id: "review".into(),
                next_hop: 1
            }
        );
        assert_eq!(
            resolve_chain_next(&step, true, &["review".into(), "build".into()], 3),
            ChainResolution::StoppedCycle {
                repeated_rule_id: "review".into()
            }
        );
        assert_eq!(
            resolve_chain_next(&step, true, &["a".into(), "b".into(), "build".into()], 3),
            ChainResolution::StoppedHopLimit { max_hops: 3 }
        );
    }

    #[test]
    fn leaked_key_scanner_flags_added_secrets_without_echoing_secret_values() {
        let fake_aws = ["AKIA", "IOSFODNN7EXAMPLE"].concat();
        let fake_gh = ["ghp_", "1234567890abcdef1234567890abcdef1234"].concat();
        let fake_assign = ["API_KEY=\"", "9f8e7d6c5b4a3210fedcba98", "\""].concat();
        let diff = format!(
            "diff --git a/config.env b/config.env\n\
--- a/config.env\n\
+++ b/config.env\n\
-{fake_aws}\n\
+{fake_gh}\n\
+{fake_assign}\n\
+API_KEY=\"example_placeholder_value_12345\"\n"
        );

        let findings = scan_diff_for_leaked_keys(&diff);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].rule_id, "github_token");
        assert_eq!(findings[0].file_path.as_deref(), Some("config.env"));
        assert_eq!(findings[1].rule_id, "secret_assignment");

        // Ensure raw secret values never appear anywhere in findings output.
        let serialized = serde_json::to_string(&findings).unwrap();
        assert!(!serialized.contains(&fake_gh));
        assert!(!serialized.contains("9f8e7d6c5b4a3210fedcba98"));
        assert!(!serialized.contains(&fake_aws));

        let preset = security_leaked_key_scan_preset();
        assert_eq!(preset.id, "security-leaked-key-scan");
        assert!(!preset.prompt.to_ascii_lowercase().contains("harness"));
    }
}
