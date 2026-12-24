//! Deterministic Safety Guard rule engine for bot and automation approvals.
//!
//! Evaluation precedence is fixed and non-overridable:
//! `ExplicitDeny > HardcodedHighRiskGuard (AlwaysAsk) > ExplicitAllow > DefaultAsk`.
//!
//! In addition, `lasting_only` permission prompts can never be auto-approved:
//! unless rejected by an `ExplicitDeny`, they always resolve to `AlwaysAsk`.

use serde::{Deserialize, Serialize};

use crate::model::{ConnectorKind, now_ms};

const AUDIT_PREVIEW_MAX_CHARS: usize = 240;

/// Final action returned by [`SafetyGuard::evaluate`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardAction {
    /// Immediately reject the requested action.
    Deny,
    /// Require explicit human approval; cannot be bypassed by allow rules.
    AlwaysAsk,
    /// Auto-approve via an explicit allow rule (low-risk, non-lasting only).
    Allow,
    /// Default fallback when no rule matched: ask the human for approval.
    Ask,
}

impl GuardAction {
    /// Returns true if the daemon must pause and obtain human confirmation.
    pub fn requires_human_approval(&self) -> bool {
        matches!(self, Self::AlwaysAsk | Self::Ask)
    }

    /// Returns true if the request may proceed without prompting.
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow)
    }

    /// Returns true if the request was explicitly blocked.
    pub fn is_denied(&self) -> bool {
        matches!(self, Self::Deny)
    }
}

/// Precedence layer that produced a [`GuardDecision`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardSource {
    ExplicitDeny,
    HardcodedHighRiskGuard,
    LastingOnlyPrompt,
    ExplicitAllow,
    DefaultAsk,
}

/// Whether a user-defined [`GuardRule`] allows or denies matching requests.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardRuleKind {
    Allow,
    Deny,
}

/// Matching mode applied to a [`GuardRule`]'s `pattern`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    /// Uses `*` wildcard glob matching when `pattern` contains `*`, otherwise
    /// performs case-insensitive substring matching.
    #[default]
    Auto,
    Exact,
    Prefix,
    Contains,
    Glob,
}

/// User-configured allow or deny rule evaluated by [`SafetyGuard`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GuardRule {
    pub id: String,
    pub kind: GuardRuleKind,
    /// Optional tool filter (case-insensitive exact or `*` wildcard).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    pub pattern: String,
    #[serde(default)]
    pub match_mode: MatchMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl GuardRule {
    /// Builds an explicit allow rule using `MatchMode::Auto`.
    pub fn allow(id: impl Into<String>, pattern: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: GuardRuleKind::Allow,
            tool: None,
            pattern: pattern.into(),
            match_mode: MatchMode::Auto,
            note: None,
        }
    }

    /// Builds an explicit deny rule using `MatchMode::Auto`.
    pub fn deny(id: impl Into<String>, pattern: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: GuardRuleKind::Deny,
            tool: None,
            pattern: pattern.into(),
            match_mode: MatchMode::Auto,
            note: None,
        }
    }

    /// Restricts this rule to a specific tool name or `*` wildcard pattern.
    pub fn for_tool(mut self, tool: impl Into<String>) -> Self {
        self.tool = Some(tool.into());
        self
    }

    /// Overrides the matching strategy.
    pub fn with_mode(mut self, mode: MatchMode) -> Self {
        self.match_mode = mode;
        self
    }

    fn matches(&self, tool_lower: &str, combined_lower: &str) -> bool {
        if let Some(ref rule_tool) = self.tool {
            let rule_tool_lower = rule_tool.trim().to_ascii_lowercase();
            if !rule_tool_lower.is_empty() && !wildcard_match(&rule_tool_lower, tool_lower) {
                return false;
            }
        }
        let pattern_lower = collapse_whitespace(&self.pattern.to_ascii_lowercase());
        if pattern_lower.is_empty() {
            return false;
        }
        match self.match_mode {
            MatchMode::Auto => {
                if pattern_lower.contains('*') {
                    wildcard_match(&pattern_lower, combined_lower)
                } else {
                    combined_lower.contains(&pattern_lower)
                }
            }
            MatchMode::Exact => combined_lower == pattern_lower,
            MatchMode::Prefix => combined_lower.starts_with(&pattern_lower),
            MatchMode::Contains => combined_lower.contains(&pattern_lower),
            MatchMode::Glob => wildcard_match(&pattern_lower, combined_lower),
        }
    }
}

/// Incoming approval request evaluated by [`SafetyGuard`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GuardRequest {
    pub bot_id: String,
    pub tool: String,
    pub command_or_target: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// True when the approval prompt grants a persistent/lasting permission.
    /// Safety Guard refuses to auto-approve these even when an allow rule matches.
    #[serde(default)]
    pub lasting_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<ConnectorKind>,
}

impl GuardRequest {
    /// Creates a minimal non-lasting guard request.
    pub fn new(
        bot_id: impl Into<String>,
        tool: impl Into<String>,
        command_or_target: impl Into<String>,
    ) -> Self {
        Self {
            bot_id: bot_id.into(),
            tool: tool.into(),
            command_or_target: command_or_target.into(),
            args: Vec::new(),
            lasting_only: false,
            actor: None,
            connector: None,
        }
    }

    fn combined_target(&self) -> String {
        self.combined_from(&self.command_or_target)
    }

    /// The call as each of its tool's names, for rules written for either.
    fn rule_views(&self) -> Vec<(String, String)> {
        let tool = self.tool.trim();
        bot_tool_names(tool)
            .into_iter()
            .map(|name| {
                // A call with no target of its own carries its tool's name there.
                let target = if self.command_or_target.trim() == tool {
                    name
                } else {
                    self.command_or_target.as_str()
                };
                (
                    name.to_ascii_lowercase(),
                    collapse_whitespace(&self.combined_from(target).to_ascii_lowercase()),
                )
            })
            .collect()
    }

    fn combined_from(&self, target: &str) -> String {
        let mut out = target.to_string();
        for arg in &self.args {
            if !arg.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(arg);
            }
        }
        out
    }
}

/// Bot tools that were renamed, as `(current, old)`. The old name still works,
/// and a rule, grant or approval written for one covers the other.
const RENAMED_BOT_TOOLS: &[(&str, &str)] = &[
    ("ask_person", "bot_ask_user"),
    ("message_bot", "bot_handoff"),
];

/// The current name of a bot tool, whichever of its names was used.
pub fn canonical_bot_tool(name: &str) -> &str {
    RENAMED_BOT_TOOLS
        .iter()
        .find(|(_, old)| *old == name)
        .map_or(name, |(current, _)| current)
}

/// Every name `name`'s tool goes by, starting with `name` itself.
pub fn bot_tool_names(name: &str) -> Vec<&str> {
    let mut names = vec![name];
    for (current, old) in RENAMED_BOT_TOOLS {
        if name == *current {
            names.push(old);
        } else if name == *old {
            names.push(current);
        }
    }
    names
}

/// Structured outcome from evaluating one [`GuardRequest`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GuardDecision {
    pub action: GuardAction,
    pub source: GuardSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_rule_id: Option<String>,
    #[serde(default)]
    pub high_risk_matches: Vec<String>,
    pub lasting_only_blocked: bool,
    pub reason: String,
}

/// Immutable audit record suitable for appending to a bot activity log.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GuardAuditEntry {
    pub timestamp_ms: i64,
    pub bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<ConnectorKind>,
    pub tool: String,
    pub target_preview: String,
    pub lasting_only: bool,
    pub decision: GuardDecision,
}

/// Deterministic approval rule engine with non-overridable high-risk guards.
#[derive(Clone, Debug, Default)]
pub struct SafetyGuard {
    deny_rules: Vec<GuardRule>,
    allow_rules: Vec<GuardRule>,
}

impl SafetyGuard {
    /// Constructs a `SafetyGuard` from mixed allow and deny rules.
    /// Rule insertion order within each tier is preserved for determinism.
    pub fn new(rules: Vec<GuardRule>) -> Self {
        let mut deny_rules = Vec::new();
        let mut allow_rules = Vec::new();
        for rule in rules {
            match rule.kind {
                GuardRuleKind::Deny => deny_rules.push(rule),
                GuardRuleKind::Allow => allow_rules.push(rule),
            }
        }
        Self {
            deny_rules,
            allow_rules,
        }
    }

    /// Evaluates `request` strictly in order:
    /// `ExplicitDeny > HardcodedHighRiskGuard (AlwaysAsk) > ExplicitAllow > DefaultAsk`,
    /// refusing to auto-approve `lasting_only` prompts.
    pub fn evaluate(&self, request: &GuardRequest) -> GuardDecision {
        self.evaluate_call(request, None)
    }

    /// [`Self::evaluate`] for a call that is partly text to store, such as a
    /// document body: the shell and SQL checks read only `command_text`. Deny
    /// rules and the other high-risk checks still read the whole call.
    pub fn evaluate_call(
        &self,
        request: &GuardRequest,
        command_text: Option<&str>,
    ) -> GuardDecision {
        let tool_lower = request.tool.trim().to_ascii_lowercase();
        let raw_combined = request.combined_target();
        let views = request.rule_views();
        let hits = |rule: &&GuardRule| views.iter().any(|(tool, text)| rule.matches(tool, text));
        let high_risk = detect_high_risk(
            &tool_lower,
            &raw_combined,
            command_text.unwrap_or(&raw_combined),
        );
        let high_risk_ids: Vec<String> = high_risk.iter().map(|m| m.id.to_string()).collect();

        // 1. ExplicitDeny always wins.
        if let Some(rule) = self.deny_rules.iter().find(hits) {
            return GuardDecision {
                action: GuardAction::Deny,
                source: GuardSource::ExplicitDeny,
                matched_rule_id: Some(rule.id.clone()),
                high_risk_matches: high_risk_ids,
                lasting_only_blocked: request.lasting_only,
                reason: format!("Denied by explicit rule '{}'", rule.id),
            };
        }

        // 2. HardcodedHighRiskGuard cannot be overridden by any ExplicitAllow.
        if let Some(first) = high_risk.first() {
            let detail = if high_risk.len() == 1 {
                first.summary.to_string()
            } else {
                format!(
                    "{} ({} high-risk checks matched)",
                    first.summary,
                    high_risk.len()
                )
            };
            return GuardDecision {
                action: GuardAction::AlwaysAsk,
                source: GuardSource::HardcodedHighRiskGuard,
                matched_rule_id: Some(first.id.to_string()),
                high_risk_matches: high_risk_ids,
                lasting_only_blocked: request.lasting_only,
                reason: format!("High-risk guard requires approval: {detail}"),
            };
        }

        // 3. Lasting-only prompts can never be auto-approved.
        if request.lasting_only {
            return GuardDecision {
                action: GuardAction::AlwaysAsk,
                source: GuardSource::LastingOnlyPrompt,
                matched_rule_id: None,
                high_risk_matches: Vec::new(),
                lasting_only_blocked: true,
                reason: "Lasting-only permission prompts always require explicit human approval"
                    .to_string(),
            };
        }

        // 4. ExplicitAllow for low-risk, non-lasting actions.
        if let Some(rule) = self.allow_rules.iter().find(hits) {
            return GuardDecision {
                action: GuardAction::Allow,
                source: GuardSource::ExplicitAllow,
                matched_rule_id: Some(rule.id.clone()),
                high_risk_matches: Vec::new(),
                lasting_only_blocked: false,
                reason: format!("Allowed by explicit rule '{}'", rule.id),
            };
        }

        // 5. DefaultAsk fallback.
        GuardDecision {
            action: GuardAction::Ask,
            source: GuardSource::DefaultAsk,
            matched_rule_id: None,
            high_risk_matches: Vec::new(),
            lasting_only_blocked: false,
            reason: "No explicit rule matched; asking for approval by default".to_string(),
        }
    }

    /// Evaluates `request` and builds a timestamped [`GuardAuditEntry`].
    pub fn evaluate_with_audit(&self, request: &GuardRequest) -> (GuardDecision, GuardAuditEntry) {
        self.evaluate_with_audit_at(request, now_ms())
    }

    /// Evaluates `request` and builds a [`GuardAuditEntry`] stamped with
    /// `timestamp_ms` for deterministic replay and testing.
    pub fn evaluate_with_audit_at(
        &self,
        request: &GuardRequest,
        timestamp_ms: i64,
    ) -> (GuardDecision, GuardAuditEntry) {
        let decision = self.evaluate(request);
        let entry = GuardAuditEntry {
            timestamp_ms,
            bot_id: request.bot_id.clone(),
            actor: request.actor.clone(),
            connector: request.connector,
            tool: request.tool.clone(),
            target_preview: sanitize_preview(&request.combined_target()),
            lasting_only: request.lasting_only,
            decision: decision.clone(),
        };
        (decision, entry)
    }
}

#[derive(Clone, Copy, Debug)]
struct HighRiskMatch {
    id: &'static str,
    summary: &'static str,
}

/// Evaluates all hardcoded high-risk checks in deterministic order.
pub fn detect_high_risk_ids(tool: &str, command_or_target: &str) -> Vec<&'static str> {
    let tool_lower = tool.trim().to_ascii_lowercase();
    detect_high_risk(&tool_lower, command_or_target, command_or_target)
        .into_iter()
        .map(|m| m.id)
        .collect()
}

/// `raw` is the whole call; `command_text` is the part that could be run.
fn detect_high_risk(tool_lower: &str, raw: &str, command_text: &str) -> Vec<HighRiskMatch> {
    let commands = expand_shell_payloads(command_text);
    let payloads = expand_shell_payloads(raw);
    let mut matches = Vec::new();

    if commands.iter().any(|p| has_privilege_escalation(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.privilege_escalation",
            summary: "privilege escalation command (sudo/doas/su/runas)",
        });
    }
    if commands.iter().any(|p| has_recursive_force_delete(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.recursive_force_delete",
            summary: "recursive forced file deletion (rm -rf or equivalent)",
        });
    }
    if commands.iter().any(|p| has_git_force_push(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.git_force_push",
            summary: "destructive git force push",
        });
    }
    if commands.iter().any(|p| has_remote_pipe_to_shell(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.remote_pipe_to_shell",
            summary: "remote download piped directly into a shell or interpreter",
        });
    }
    if commands.iter().any(|p| has_powershell_eval(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.powershell_eval",
            summary: "PowerShell dynamic evaluation (Invoke-Expression / iex)",
        });
    }
    if payloads.iter().any(|p| has_credential_or_secret_access(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.credential_secret_access",
            summary: "credential, private key, .env, or keychain access",
        });
    }
    if commands.iter().any(|p| has_destructive_sql(p)) {
        matches.push(HighRiskMatch {
            id: "high_risk.destructive_sql",
            summary: "destructive SQL statement (DROP/TRUNCATE)",
        });
    }
    if has_financial_payment(tool_lower, &payloads) {
        matches.push(HighRiskMatch {
            id: "high_risk.financial_payment",
            summary: "financial or payment action",
        });
    }

    matches
}

/// Expands nested shell strings such as `bash -c "rm -rf /"` or
/// `pwsh -Command "iex ..."` up to a small fixed depth so wrapper quotes cannot
/// bypass high-risk command inspection.
fn expand_shell_payloads(raw: &str) -> Vec<String> {
    let mut out = vec![raw.to_string()];
    let mut cursor = 0;
    const MAX_EXPANSIONS: usize = 8;

    while cursor < out.len() && out.len() < MAX_EXPANSIONS {
        let current = out[cursor].clone();
        cursor += 1;
        let tokens = tokenize_shell(&current);
        for (idx, window) in tokens.windows(2).enumerate() {
            let flag = window[0].to_ascii_lowercase();
            let candidate = &window[1];
            let is_env_split = (flag == "-s" || flag == "--split-string")
                && idx > 0
                && basename_lower(&tokens[idx - 1]) == "env";
            let is_exec_flag = matches!(
                flag.as_str(),
                "-c" | "/c" | "-lc" | "-ic" | "-command" | "-encodedcommand"
            ) || is_env_split;
            if is_exec_flag
                && !candidate.is_empty()
                && !out.iter().any(|seen| seen == candidate)
                && out.len() < MAX_EXPANSIONS
            {
                out.push(candidate.clone());
            }
        }
    }
    out
}

fn has_privilege_escalation(text: &str) -> bool {
    for segment in split_command_segments(text) {
        let tokens = tokenize_shell(&segment);
        let Some(first_idx) = skip_wrappers_inner(&tokens, false) else {
            continue;
        };
        let cmd = basename_lower(&tokens[first_idx]);
        if matches!(cmd.as_str(), "sudo" | "doas" | "pkexec" | "runas") {
            return true;
        }
        if cmd == "su" {
            let rest = &tokens[first_idx + 1..];
            if rest.is_empty()
                || rest.iter().any(|t| {
                    let tl = t.to_ascii_lowercase();
                    tl == "-c" || tl == "--command" || tl == "-" || tl == "root"
                })
            {
                return true;
            }
        }
    }
    false
}

fn has_recursive_force_delete(text: &str) -> bool {
    for segment in split_command_segments(text) {
        let tokens = tokenize_shell(&segment);
        let Some(idx) = skip_wrappers(&tokens) else {
            continue;
        };
        let cmd = basename_lower(&tokens[idx]);
        let args = &tokens[idx + 1..];

        if cmd == "rm" || cmd == "rm.exe" {
            let mut has_recursive = false;
            let mut has_force = false;
            for arg in args {
                if arg == "--" {
                    break;
                }
                if arg == "--recursive" {
                    has_recursive = true;
                } else if arg == "--force" {
                    has_force = true;
                } else if arg.starts_with('-') && !arg.starts_with("--") && arg.len() > 1 {
                    for ch in arg[1..].chars() {
                        if ch == 'r' || ch == 'R' {
                            has_recursive = true;
                        } else if ch == 'f' {
                            has_force = true;
                        }
                    }
                }
            }
            if has_recursive && has_force {
                return true;
            }
        }

        if matches!(cmd.as_str(), "remove-item" | "ri" | "del" | "rd" | "erase") {
            let mut has_recurse = false;
            let mut has_force = false;
            for arg in args {
                let lower = arg.to_ascii_lowercase();
                if lower == "-recurse" || lower == "-r" {
                    has_recurse = true;
                } else if lower == "-force" || lower == "-fo" {
                    has_force = true;
                }
            }
            if has_recurse && has_force {
                return true;
            }
        }

        if matches!(cmd.as_str(), "rmdir" | "rd") {
            let has_s = args.iter().any(|a| a.eq_ignore_ascii_case("/s"));
            let has_q = args.iter().any(|a| a.eq_ignore_ascii_case("/q"));
            if has_s && has_q {
                return true;
            }
        }
    }
    false
}

fn has_git_force_push(text: &str) -> bool {
    for segment in split_command_segments(text) {
        let tokens = tokenize_shell(&segment);
        let Some(idx) = skip_wrappers(&tokens) else {
            continue;
        };
        let cmd = basename_lower(&tokens[idx]);
        if cmd != "git" && cmd != "git.exe" {
            continue;
        }
        let mut cursor = idx + 1;
        while cursor < tokens.len() {
            let tok = tokens[cursor].as_str();
            if matches!(
                tok,
                "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env"
            ) {
                cursor += 2;
                continue;
            }
            if tok.starts_with('-') {
                cursor += 1;
                continue;
            }
            break;
        }
        if cursor >= tokens.len() || !tokens[cursor].eq_ignore_ascii_case("push") {
            continue;
        }
        for arg in &tokens[cursor + 1..] {
            if arg == "--" {
                continue;
            }
            let lower = arg.to_ascii_lowercase();
            if lower == "--force"
                || lower == "-f"
                || lower == "--force-with-lease"
                || lower.starts_with("--force-with-lease=")
                || lower == "--force-if-includes"
            {
                return true;
            }
            if arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('f') {
                return true;
            }
            // Git force refspec syntax: `git push origin +main` or `+HEAD:main`.
            if arg.starts_with('+') && arg.len() > 1 {
                return true;
            }
        }
    }
    false
}

fn has_remote_pipe_to_shell(text: &str) -> bool {
    let lower = collapse_whitespace(&text.to_ascii_lowercase());
    // Catch process substitution: `bash <(curl ...)` or `sh <(wget ...)`.
    for shell in ["sh ", "bash ", "zsh ", "dash ", "ash ", "ksh ", "fish "] {
        let mut start = 0;
        while let Some(offset) = lower[start..].find(shell) {
            let begin = start + offset;
            let boundary_ok = begin == 0 || !is_word_byte(lower.as_bytes()[begin - 1]);
            let after = &lower[begin + shell.len()..];
            if boundary_ok && (after.starts_with("<(curl") || after.starts_with("<(wget")) {
                return true;
            }
            start = begin + shell.len();
        }
    }

    for statement in split_statements(text) {
        let stages = split_pipes(&statement);
        if stages.len() < 2 {
            continue;
        }
        let mut saw_fetcher = false;
        for stage in stages {
            let tokens = tokenize_shell(&stage);
            let Some(idx) = skip_wrappers(&tokens) else {
                continue;
            };
            let cmd = basename_lower(&tokens[idx]);
            if is_remote_fetcher(&cmd) {
                saw_fetcher = true;
                continue;
            }
            if saw_fetcher && is_shell_or_eval(&cmd) {
                return true;
            }
        }
    }
    false
}

fn is_remote_fetcher(cmd: &str) -> bool {
    matches!(
        cmd,
        "curl"
            | "curl.exe"
            | "wget"
            | "wget.exe"
            | "invoke-webrequest"
            | "iwr"
            | "invoke-restmethod"
            | "irm"
    )
}

fn is_shell_or_eval(cmd: &str) -> bool {
    matches!(
        cmd,
        "sh" | "bash"
            | "zsh"
            | "dash"
            | "ash"
            | "ksh"
            | "fish"
            | "pwsh"
            | "pwsh.exe"
            | "powershell"
            | "powershell.exe"
            | "cmd"
            | "cmd.exe"
            | "iex"
            | "invoke-expression"
            | "python"
            | "python3"
            | "node"
            | "perl"
            | "ruby"
    )
}

fn has_powershell_eval(text: &str) -> bool {
    for segment in split_command_segments(text) {
        let tokens = tokenize_shell(&segment);
        for (i, tok) in tokens.iter().enumerate() {
            let cleaned = tok
                .trim_start_matches('&')
                .trim_start_matches('.')
                .to_ascii_lowercase();
            let head = cleaned.split('(').next().unwrap_or("");
            if head == "invoke-expression" {
                return true;
            }
            if head == "iex" {
                // Treat `iex` as PowerShell evaluation when it leads the
                // segment (after wrappers/call operator) or uses call syntax `iex(...)`.
                let is_call_syntax = cleaned.starts_with("iex(");
                let is_cmd_pos = skip_wrappers(&tokens) == Some(i)
                    || (i > 0 && (tokens[i - 1] == "&" || tokens[i - 1] == "."));
                if is_call_syntax || is_cmd_pos {
                    return true;
                }
            }
        }
    }
    false
}

fn has_credential_or_secret_access(text: &str) -> bool {
    let normalized = collapse_whitespace(&text.replace('\\', "/").to_ascii_lowercase());

    const KEYCHAIN_PHRASES: &[&str] = &[
        "security find-generic-password",
        "security find-internet-password",
        "security dump-keychain",
        "secret-tool lookup",
        "secret-tool search",
        "cmdkey /list",
        "vault kv get",
        "keyctl print",
        "gpg --export-secret",
        "pass show",
    ];
    if KEYCHAIN_PHRASES
        .iter()
        .any(|phrase| contains_phrase(&normalized, phrase))
    {
        return true;
    }

    const PATH_MARKERS: &[&str] = &[
        ".aws/credentials",
        ".aws/config",
        ".docker/config.json",
        ".kube/config",
        "application_default_credentials.json",
        ".git-credentials",
    ];
    if PATH_MARKERS
        .iter()
        .any(|marker| normalized.contains(marker))
    {
        return true;
    }

    for raw_tok in text.split(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '|' | '&' | '(' | ')' | ',' | '=')
    }) {
        if raw_tok.is_empty() {
            continue;
        }
        let tok = raw_tok
            .replace('\\', "/")
            .trim_start_matches(['<', '>'])
            .trim_end_matches([':', ')', ']', '}'])
            .to_ascii_lowercase();
        let file = tok.rsplit('/').next().unwrap_or(&tok);
        if file.is_empty() {
            continue;
        }

        if is_sensitive_env_file(file) {
            return true;
        }

        if matches!(
            file,
            "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "id_dsa"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
                | ".envrc"
                | "secrets.json"
                | "credentials.json"
                | "token.json"
        ) {
            return true;
        }

        if file.ends_with(".pem")
            || file.ends_with(".key")
            || file.ends_with(".p12")
            || file.ends_with(".pfx")
            || file.ends_with(".kdbx")
            || file.ends_with(".keychain")
            || file.ends_with(".keychain-db")
        {
            return true;
        }
    }
    false
}

fn is_sensitive_env_file(file: &str) -> bool {
    if file == ".env" {
        return true;
    }
    if file.starts_with(".env.") {
        return !matches!(file, ".env.example" | ".env.sample" | ".env.template");
    }
    false
}

fn has_destructive_sql(text: &str) -> bool {
    let normalized = collapse_whitespace(&text.to_ascii_lowercase());
    const SQL_PATTERNS: &[&str] = &[
        "drop table",
        "drop temporary table",
        "drop database",
        "drop schema",
        "truncate table",
    ];
    SQL_PATTERNS
        .iter()
        .any(|pat| contains_phrase(&normalized, pat))
}

fn has_financial_payment(tool_lower: &str, payloads: &[String]) -> bool {
    const PAYMENT_TOOL_MARKERS: &[&str] = &[
        "payment",
        "payout",
        "billing_charge",
        "stripe_charge",
        "stripe_transfer",
        "wire_transfer",
        "bank_transfer",
        "transfer_funds",
        "crypto_send",
        "wallet_send",
        "invoice_pay",
        "issue_refund",
    ];
    if PAYMENT_TOOL_MARKERS
        .iter()
        .any(|marker| tool_lower.contains(marker))
    {
        return true;
    }

    const PAYMENT_PHRASES: &[&str] = &[
        "stripe charges create",
        "stripe transfers create",
        "stripe payouts create",
        "stripe refunds create",
        "stripe payment_intents confirm",
        "api.stripe.com/v1/charges",
        "api.stripe.com/v1/transfers",
        "api.stripe.com/v1/payouts",
        "api.stripe.com/v1/refunds",
        "api.stripe.com/v1/payment_intents",
        "api.paypal.com/v1/payments",
        "api.paypal.com/v2/payments",
        "wire_transfer",
        "wire transfer",
        "bank_transfer",
        "bank transfer",
        "send_payment",
        "send payment",
        "transfer_funds",
        "transfer funds",
        "initiate_payout",
        "execute_payment",
        "crypto_transfer",
        "eth_sendtransaction",
    ];

    for payload in payloads {
        let normalized = collapse_whitespace(&payload.to_ascii_lowercase());
        if PAYMENT_PHRASES
            .iter()
            .any(|phrase| contains_phrase(&normalized, phrase))
        {
            return true;
        }
    }
    false
}

fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(needle) {
        let begin = start + offset;
        let end = begin + needle.len();
        let left_ok = begin == 0 || !is_word_byte(haystack.as_bytes()[begin - 1]);
        let right_ok = end == haystack.len() || !is_word_byte(haystack.as_bytes()[end]);
        if left_ok && right_ok {
            return true;
        }
        start = begin + 1;
    }
    false
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_wrappers(tokens: &[String]) -> Option<usize> {
    skip_wrappers_inner(tokens, true)
}

fn skip_wrappers_inner(tokens: &[String], skip_privilege_wrappers: bool) -> Option<usize> {
    let mut idx = 0;
    while idx < tokens.len() {
        let tok = &tokens[idx];
        if is_env_assignment(tok) || tok == "&" || tok == "." || tok == "!" {
            idx += 1;
            continue;
        }
        let base = basename_lower(tok);
        let is_non_priv_wrapper = matches!(
            base.as_str(),
            "env" | "command" | "nohup" | "time" | "nice" | "stdbuf" | "exec" | "builtin"
        );
        let is_priv_wrapper =
            skip_privilege_wrappers && matches!(base.as_str(), "sudo" | "doas" | "pkexec");

        if is_non_priv_wrapper || is_priv_wrapper {
            idx += 1;
            while idx < tokens.len() {
                let opt = tokens[idx].as_str();
                if opt == "--" {
                    idx += 1;
                    break;
                }
                if !opt.starts_with('-') || opt == "-" {
                    break;
                }
                if wrapper_flag_takes_value(&base, opt) {
                    idx += 2;
                } else {
                    idx += 1;
                }
            }
            continue;
        }
        return Some(idx);
    }
    None
}

fn wrapper_flag_takes_value(wrapper: &str, opt: &str) -> bool {
    // `--flag=value` already carries its argument inline.
    if opt.contains('=') {
        return false;
    }
    match wrapper {
        "sudo" => matches!(
            opt,
            "-u" | "--user"
                | "-g"
                | "--group"
                | "-h"
                | "--host"
                | "-p"
                | "--prompt"
                | "-r"
                | "--role"
                | "-t"
                | "--type"
                | "-C"
                | "--close-from"
                | "-D"
                | "--chdir"
                | "-T"
                | "--command-timeout"
                | "-U"
                | "--other-user"
                | "-R"
                | "--chroot"
        ),
        "doas" => matches!(opt, "-u" | "-C"),
        "pkexec" => opt == "--user",
        "env" => matches!(
            opt,
            "-u" | "--unset"
                | "-C"
                | "--chdir"
                | "-S"
                | "--split-string"
                | "--default-signal"
                | "--ignore-signal"
                | "--block-signal"
        ),
        "nice" => matches!(opt, "-n" | "--adjustment"),
        "time" => matches!(opt, "-f" | "--format" | "-o" | "--output"),
        "stdbuf" => matches!(opt, "-i" | "--input" | "-o" | "--output" | "-e" | "--error"),
        "exec" => opt == "-a",
        _ => false,
    }
}

fn is_env_assignment(tok: &str) -> bool {
    let Some((key, _)) = tok.split_once('=') else {
        return false;
    };
    !key.is_empty()
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !key.as_bytes()[0].is_ascii_digit()
}

fn basename_lower(token: &str) -> String {
    let normalized = token.replace('\\', "/");
    normalized
        .rsplit('/')
        .next()
        .unwrap_or(&normalized)
        .trim_start_matches(['(', '`'])
        .to_ascii_lowercase()
}

fn split_statements(input: &str) -> Vec<String> {
    split_outside_quotes(input, &["&&", "||", ";", "\n", "\r"])
}

fn split_pipes(input: &str) -> Vec<String> {
    split_outside_quotes(input, &["|"])
}

fn split_command_segments(input: &str) -> Vec<String> {
    split_outside_quotes(input, &["&&", "||", "|", ";", "\n", "\r", "$(", "`"])
}

fn split_outside_quotes(input: &str, seps: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();

        if escaped {
            buf.push(ch);
            escaped = false;
            i += ch_len;
            continue;
        }

        if ch == '\\' && quote != Some('\'') {
            buf.push(ch);
            escaped = true;
            i += ch_len;
            continue;
        }

        if let Some(q) = quote {
            buf.push(ch);
            if ch == q {
                quote = None;
            }
            i += ch_len;
            continue;
        }

        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            buf.push(ch);
            i += ch_len;
            continue;
        }

        let matched_sep = seps.iter().find(|sep| input[i..].starts_with(**sep));
        if let Some(sep) = matched_sep {
            let trimmed = buf.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            buf.clear();
            i += sep.len();
            continue;
        }

        buf.push(ch);
        i += ch_len;
    }

    let trimmed = buf.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    out
}

fn tokenize_shell(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote == Some('"') {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            continue;
        }
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Iterative linear-time `*` wildcard matcher (no regex or backtracking blowup).
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(star) = star_idx {
            pi = star + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn sanitize_preview(raw: &str) -> String {
    let single = collapse_whitespace(raw);
    let mut chars = single.chars();
    let preview: String = chars.by_ref().take(AUDIT_PREVIEW_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{preview}...")
    } else {
        preview
    }
}
