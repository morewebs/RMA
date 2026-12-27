//! SSRF / Cloud-Metadata Target Guard for remote AG-UI/Mastra/MCP endpoints,
//! Turn Reliability Hooks (stop-hook, circular loop breaker, 5-step progress
//! reminder, safety-refusal model fallback, context-overflow parser & tool
//! output compactor), Teach-a-Bot `SENSITIVE_FIELD` demonstration redactor,
//! and Pre-Run Skill Tool Narrowing + stateless `search_tools` virtualization.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::hash::sha256_hex;

/// Maximum consecutive stop-hook nudges before letting a run conclude.
pub const MAX_STOP_HOOK_NUDGES: u8 = 2;
/// Consecutive silent tool-only steps before injecting a progress reminder.
pub const SILENT_STEP_PROGRESS_THRESHOLD: u32 = 5;
/// Small-catalogue threshold below which all granted App tools are offered directly.
pub const TOOL_NARROWING_FAST_PATH_MAX: usize = 12;
/// Threshold past which overflow App tools defer behind `search_tools`.
pub const TOOL_VIRTUALIZATION_THRESHOLD: usize = 50;
/// Provider hard tool schema ceiling (OpenAI Chat Completions cap).
pub const PROVIDER_MAX_TOOL_SCHEMAS: usize = 128;

/// Errors returned by SSRF target guard validation.
#[derive(Debug, Error, Eq, PartialEq)]
pub enum TargetGuardError {
    #[error("invalid URL '{0}': {1}")]
    InvalidUrl(String, String),
    #[error("scheme '{0}' is not allowed; only http and https are permitted")]
    DisallowedScheme(String),
    #[error("target host '{0}' is blocked (cloud metadata or private/loopback address)")]
    BlockedHost(String),
    #[error("wildcard entries are forbidden in allowed hosts: '{0}'")]
    WildcardNotAllowed(String),
}

/// Validates a remote AG-UI, Mastra, or custom MCP endpoint URL against cloud
/// metadata endpoints, loopback, link-local, and RFC1918 private addresses
/// unless explicitly pinned by exact `host` or `host:port` in `allowed_hosts`.
pub fn validate_remote_target_url(
    raw_url: &str,
    allowed_hosts: &[String],
) -> Result<(String, u16), TargetGuardError> {
    for allowed in allowed_hosts {
        if allowed.contains('*') {
            return Err(TargetGuardError::WildcardNotAllowed(allowed.clone()));
        }
    }
    let trimmed = raw_url.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(TargetGuardError::InvalidUrl(
            raw_url.to_string(),
            "missing scheme".to_string(),
        ));
    };
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "http" && scheme_lower != "https" {
        return Err(TargetGuardError::DisallowedScheme(scheme_lower));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    if authority.is_empty() || authority.contains('@') {
        return Err(TargetGuardError::InvalidUrl(
            raw_url.to_string(),
            "invalid or userinfo-bearing authority".to_string(),
        ));
    }

    let default_port: u16 = if scheme_lower == "https" { 443 } else { 80 };
    let (host, port) = parse_host_port(authority, default_port)?;
    let host_lower = host.to_ascii_lowercase();

    // Always block cloud metadata hostnames even if allowlisted.
    if is_cloud_metadata_host(&host_lower) {
        return Err(TargetGuardError::BlockedHost(host_lower));
    }

    let explicitly_allowed = allowed_hosts.iter().any(|entry| {
        let e = entry.trim().to_ascii_lowercase();
        e == host_lower
            || e == format!("{host_lower}:{port}")
            || e == format!("[{host_lower}]:{port}")
    });

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_cloud_metadata_ip(ip) {
            return Err(TargetGuardError::BlockedHost(host_lower));
        }
        if is_private_or_loopback_ip(ip) && !explicitly_allowed {
            return Err(TargetGuardError::BlockedHost(host_lower));
        }
    } else if (host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".local"))
        && !explicitly_allowed
    {
        return Err(TargetGuardError::BlockedHost(host_lower));
    }

    Ok((host_lower, port))
}

/// Re-checks a resolved IP address before connecting (stops DNS rebinding and redirects to private IPs).
pub fn validate_resolved_ip(
    host: &str,
    port: u16,
    ip: IpAddr,
    allowed_hosts: &[String],
) -> Result<(), TargetGuardError> {
    if is_cloud_metadata_ip(ip) {
        return Err(TargetGuardError::BlockedHost(ip.to_string()));
    }
    let host_lower = host.to_ascii_lowercase();
    let explicitly_allowed = allowed_hosts.iter().any(|entry| {
        let e = entry.trim().to_ascii_lowercase();
        e == host_lower || e == format!("{host_lower}:{port}")
    });
    if is_private_or_loopback_ip(ip) && !explicitly_allowed {
        return Err(TargetGuardError::BlockedHost(ip.to_string()));
    }
    Ok(())
}

fn parse_host_port(authority: &str, default_port: u16) -> Result<(String, u16), TargetGuardError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((ip6, after)) = rest.split_once(']') else {
            return Err(TargetGuardError::InvalidUrl(
                authority.to_string(),
                "unclosed IPv6 bracket".to_string(),
            ));
        };
        if let Some(port_str) = after.strip_prefix(':') {
            let port = port_str.parse::<u16>().map_err(|_| {
                TargetGuardError::InvalidUrl(authority.to_string(), "invalid port".to_string())
            })?;
            return Ok((ip6.to_string(), port));
        }
        return Ok((ip6.to_string(), default_port));
    }
    if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| {
            TargetGuardError::InvalidUrl(authority.to_string(), "invalid port".to_string())
        })?;
        return Ok((h.to_string(), port));
    }
    Ok((authority.to_string(), default_port))
}

fn is_cloud_metadata_host(host_lower: &str) -> bool {
    matches!(
        host_lower,
        "metadata.google.internal"
            | "metadata"
            | "instance-data"
            | "169.254.169.254"
            | "100.100.100.200"
            | "fd00:ec2::254"
    )
}

/// The IPv4 address an IPv6 one stands for: mapped, compatible, or reached
/// through a translator (NAT64) or a tunnel (6to4) on the network.
fn embedded_v4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    let from = |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
    let parts = v6.segments();
    match parts {
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low]
        | [0x64, 0xff9b, 0, 0, 0, 0, high, low]
        | [0x64, 0xff9b, 1, _, _, _, high, low]
        | [0x2002, high, low, _, _, _, _, _] => Some(from(high, low)),
        _ => None,
    }
}

fn is_cloud_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4 == Ipv4Addr::new(169, 254, 169, 254) || v4 == Ipv4Addr::new(100, 100, 100, 200)
        }
        IpAddr::V6(v6) => {
            let ec2: Ipv6Addr = "fd00:ec2::254".parse().unwrap_or(Ipv6Addr::UNSPECIFIED);
            v6 == ec2 || embedded_v4(v6).is_some_and(|v4| is_cloud_metadata_ip(IpAddr::V4(v4)))
        }
    }
}

fn is_private_or_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1])) // CGNAT
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
                || embedded_v4(v6).is_some_and(|v4| is_private_or_loopback_ip(IpAddr::V4(v4)))
        }
    }
}

// ---- Turn Reliability Pipeline ----

/// Verdict from the circular tool-call loop breaker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoopVerdict {
    Continue,
    WarnInjectTransient,
    StopLoopSynthesize,
}

/// Tracks turn-level reliability counters for stop-hook, loop detection, and 5-step reminders.
#[derive(Clone, Debug, Default)]
pub struct TurnReliability {
    stop_hook_nudges: u8,
    silent_steps: u32,
    recent_step_hashes: Vec<String>,
}

impl TurnReliability {
    /// Checks whether a text-only response prematurely promises an action or
    /// leaves an unattended goal unfinished without calling `ask_person`.
    /// Capped at 2 consecutive nudges (reset on any tool call).
    pub fn check_stop_hook(
        &mut self,
        reply: &str,
        unattended: bool,
        called_ask_person: bool,
    ) -> Option<&'static str> {
        if called_ask_person || self.stop_hook_nudges >= MAX_STOP_HOOK_NUDGES {
            return None;
        }
        let lower = reply.trim().to_ascii_lowercase();
        let promises_next = [
            "let me check that",
            "i'll check that now",
            "i will check that now",
            "let me look into",
            "going to run",
            "i'll look that up",
        ]
        .iter()
        .any(|p| lower.contains(p));
        let unfinished_unattended = unattended
            && !lower.contains("blocker")
            && !lower.contains("completed")
            && lower.ends_with("...");

        if promises_next || unfinished_unattended {
            self.stop_hook_nudges += 1;
            return Some(
                "You promised a next step without running a tool. Complete the action now using your granted tools, or explain the exact blocker.",
            );
        }
        None
    }

    /// Records one tool call + result hash and detects circular repetition
    /// (3rd identical repeat -> transient warning; 4th -> terminate tool loop).
    pub fn record_tool_step(
        &mut self,
        tool_name: &str,
        canonical_args: &str,
        result_hash: &str,
    ) -> LoopVerdict {
        self.stop_hook_nudges = 0;
        let sig = sha256_hex(format!("{tool_name}|{canonical_args}|{result_hash}").as_bytes());
        self.recent_step_hashes.push(sig.clone());
        let tail_repeats = self
            .recent_step_hashes
            .iter()
            .rev()
            .take_while(|h| *h == &sig)
            .count();
        match tail_repeats {
            0..=2 => LoopVerdict::Continue,
            3 => LoopVerdict::WarnInjectTransient,
            _ => LoopVerdict::StopLoopSynthesize,
        }
    }

    /// Tracks consecutive tool-only steps with empty assistant prose; emits a
    /// transient reminder on every 5th silent step.
    pub fn record_silent_step(&mut self, has_assistant_prose: bool) -> Option<&'static str> {
        if has_assistant_prose {
            self.silent_steps = 0;
            return None;
        }
        self.silent_steps += 1;
        if self.silent_steps >= SILENT_STEP_PROGRESS_THRESHOLD {
            self.silent_steps = 0;
            return Some(
                "The user hasn't heard from you in a while - include one brief progress sentence with your next step.",
            );
        }
        None
    }
}

/// Recommends a fallback model when an upstream provider terminates with a safety refusal.
pub fn safety_refusal_fallback(current_model: &str, error_body: &str) -> Option<String> {
    let lower = error_body.to_ascii_lowercase();
    let is_refusal = lower.contains("safety")
        || lower.contains("content_filter")
        || lower.contains("refusal")
        || lower.contains("usage policy");
    if !is_refusal {
        return None;
    }
    let m = current_model.to_ascii_lowercase();
    if m.contains("opus") {
        Some("claude-sonnet-4-5".to_string())
    } else if m.contains("gpt-5") || m.contains("o3") {
        Some("gpt-4.1".to_string())
    } else if m.contains("gemini") && m.contains("pro") {
        Some("gemini-2.5-flash".to_string())
    } else {
        None
    }
}

/// Which budget dimension overflowed in an upstream provider 400/413/429 error.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverflowPart {
    Input,
    Output,
    Total,
}

/// Parsed provider context-window or TPM overflow error.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ContextOverflowInfo {
    pub part: OverflowPart,
    pub limit: Option<u64>,
    pub requested: Option<u64>,
    pub per_minute: bool,
}

/// Parses context-length and TPM errors across OpenAI, Anthropic, Gemini, Groq, vLLM, and llama.cpp.
pub fn parse_context_overflow(error_body: &str) -> Option<ContextOverflowInfo> {
    let lower = error_body.to_ascii_lowercase();
    let per_minute = lower.contains("tokens per minute")
        || lower.contains("tpm")
        || lower.contains("rate_limit_exceeded");
    let is_overflow = per_minute
        || lower.contains("context_length_exceeded")
        || lower.contains("maximum context length")
        || lower.contains("prompt is too long")
        || lower.contains("exceeds the available context")
        || lower.contains("max_tokens")
        || lower.contains("token count exceeds");
    if !is_overflow {
        return None;
    }
    let part = if lower.contains("max_tokens") || lower.contains("completion tokens") {
        OverflowPart::Output
    } else if lower.contains("prompt is too long") || lower.contains("input token") {
        OverflowPart::Input
    } else {
        OverflowPart::Total
    };

    let nums: Vec<u64> = error_body
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| s.len() >= 3)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    let (limit, requested) = match nums.as_slice() {
        [a, b, ..] if lower.contains("limit") && lower.find("limit") < lower.find("requested") => {
            (Some(*a), Some(*b))
        }
        [a, b, ..] if *a > *b && !lower.contains("requested") => (Some(*b), Some(*a)),
        [a, b, ..] => (Some(*a), Some(*b)),
        [a] => (Some(*a), None),
        [] => (None, None),
    };
    Some(ContextOverflowInfo {
        part,
        limit,
        requested,
        per_minute,
    })
}

/// Replaces large older tool outputs with compact stubs referencing `recall_earlier_results`.
pub fn compact_tool_output(call_id: &str, raw_output: &str, threshold_chars: usize) -> String {
    let len = raw_output.chars().count();
    if len <= threshold_chars {
        return raw_output.to_string();
    }
    format!(
        "[Result archived: {len} chars - call recall_earlier_results(\"{call_id}\") to re-read]"
    )
}

// ---- Teach a Bot SENSITIVE_FIELD Redactor (Sector 05) ----

/// Captured browser demonstration step before/after defense-in-depth scrubbing.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DemonstrationStep {
    pub seq: u64,
    pub timestamp_ms: i64,
    pub url: String,
    pub action: String,
    pub target_role: String,
    pub target_name: String,
    #[serde(default)]
    pub input_type: Option<String>,
    #[serde(default)]
    pub typed_value: Option<String>,
    #[serde(default)]
    pub sensitive: bool,
}

/// Returns true when a form field label/name/autocomplete/placeholder indicates a
/// secret or OTP field using exact word-boundary checks so words like `"shipping"`,
/// `"topping"`, and `"hotpot"` never false-positive on `pin` or `otp`.
pub fn is_sensitive_field_label(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    let phrase_hits = [
        "password",
        "passwd",
        "passcode",
        "secret",
        "one-time",
        "one time",
        "verification code",
        "security code",
        "credit card",
        "card number",
        "cc-csc",
        "cc-number",
        "new-password",
        "current-password",
    ];
    if phrase_hits.iter().any(|p| lower.contains(p)) {
        return true;
    }
    // Strict word-boundary checks for short tokens (`pin`, `otp`, `cvc`, `cvv`, `token`, `ssn`).
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| {
        matches!(
            *w,
            "pin" | "otp" | "cvc" | "cvv" | "csc" | "token" | "ssn" | "totp" | "mfa" | "2fa"
        )
    })
}

/// Scrubs emails and 32+ character high-entropy tokens from demonstration strings.
pub fn redact_pii_and_tokens(input: &str) -> String {
    let mut out = Vec::new();
    for word in input.split_whitespace() {
        let trimmed = word.trim_matches(|c: char| matches!(c, ',' | ';' | '"' | '\'' | '(' | ')'));
        if is_email_like(trimmed) || is_long_token(trimmed) {
            out.push("[redacted]");
        } else {
            out.push(word);
        }
    }
    out.join(" ")
}

fn is_email_like(word: &str) -> bool {
    if let Some((local, domain)) = word.split_once('@') {
        !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
    } else {
        false
    }
}

fn is_long_token(word: &str) -> bool {
    word.len() >= 32
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'/' | b'=' | b'-'))
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Applies defense-in-depth `SENSITIVE_FIELD`, email, and token redaction to one
/// recorded Teach-a-Bot demonstration step.
pub fn sanitize_demonstration_step(mut step: DemonstrationStep) -> DemonstrationStep {
    let is_pwd = step
        .input_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("password"));
    if step.sensitive || is_pwd || is_sensitive_field_label(&step.target_name) {
        step.sensitive = true;
        step.target_name = "[sensitive field]".to_string();
        step.typed_value = None;
    } else {
        step.target_name = redact_pii_and_tokens(&step.target_name);
        step.typed_value = step.typed_value.map(|v| redact_pii_and_tokens(&v));
    }
    step
}

// ---- Pre-Run Skill Tool Narrowing & search_tools Virtualization ----

/// Minimal metadata for a candidate tool considered during narrowing/virtualization.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ToolDescriptor {
    pub name: String,
    pub app: String,
    pub summary: String,
    pub read_only: bool,
    pub core: bool,
}

/// Skill's declared tool requirements (`skill_tools`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SkillToolBinding {
    pub slug: String,
    pub skill_tools: Vec<String>,
}

/// Result of pre-run tool narrowing and `search_tools` virtualization.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ToolSelectionPlan {
    pub active_tools: Vec<String>,
    pub deferred_tools: Vec<String>,
    pub include_search_tools: bool,
    pub matched_skills: Vec<String>,
    pub exceeded_hard_limit: bool,
}

/// Narrows granted App tools using matched skills (fail-open, never elevating grants)
/// and defers overflow App tools (> 50) behind `search_tools`, replaying any
/// previously discovered tool names deterministically from the session log.
pub fn plan_tools_for_turn(
    granted_tools: &[ToolDescriptor],
    skills: &[SkillToolBinding],
    matched_skill_slugs: &[String],
    previously_discovered_tools: &[String],
) -> ToolSelectionPlan {
    let granted_names: BTreeSet<&str> = granted_tools.iter().map(|t| t.name.as_str()).collect();
    let app_tool_count = granted_tools.iter().filter(|t| !t.core).count();

    // Step 1: Pre-run skill narrowing (only when > 12 granted app tools and >= 1 skill matches).
    let mut offered: Vec<&ToolDescriptor> = if app_tool_count <= TOOL_NARROWING_FAST_PATH_MAX
        || matched_skill_slugs.is_empty()
    {
        granted_tools.iter().collect()
    } else {
        let claimed_by_any: BTreeSet<&str> = skills
            .iter()
            .flat_map(|s| s.skill_tools.iter().map(String::as_str))
            .collect();
        let matched_set: BTreeSet<&str> = matched_skill_slugs.iter().map(String::as_str).collect();
        let matched_tools: BTreeSet<&str> = skills
            .iter()
            .filter(|s| matched_set.contains(s.slug.as_str()))
            .flat_map(|s| s.skill_tools.iter().map(String::as_str))
            .filter(|t| granted_names.contains(*t)) // Never grant ungranted tools!
            .collect();
        if matched_tools.is_empty() {
            // Fail-open to full granted set if matched skills claimed nothing granted.
            granted_tools.iter().collect()
        } else {
            granted_tools
                .iter()
                .filter(|t| {
                    t.core
                        || matched_tools.contains(t.name.as_str())
                        || !claimed_by_any.contains(t.name.as_str())
                })
                .collect()
        }
    };

    // Step 2: Stateless `search_tools` virtualization past 50 offered non-core tools.
    let non_core_count = offered.iter().filter(|t| !t.core).count();
    let mut active = Vec::new();
    let mut deferred = Vec::new();
    let mut include_search_tools = false;

    if non_core_count > TOOL_VIRTUALIZATION_THRESHOLD {
        include_search_tools = true;
        let promoted: BTreeSet<&str> = previously_discovered_tools
            .iter()
            .map(String::as_str)
            .collect();
        let matched_set: BTreeSet<&str> = matched_skill_slugs.iter().map(String::as_str).collect();
        let explicitly_matched_tools: BTreeSet<&str> = skills
            .iter()
            .filter(|s| matched_set.contains(s.slug.as_str()))
            .flat_map(|s| s.skill_tools.iter().map(String::as_str))
            .collect();

        for tool in offered.drain(..) {
            if tool.core
                || tool.app == "research"
                || promoted.contains(tool.name.as_str())
                || explicitly_matched_tools.contains(tool.name.as_str())
            {
                active.push(tool.name.clone());
            } else {
                deferred.push(tool.name.clone());
            }
        }
    } else {
        for tool in offered {
            active.push(tool.name.clone());
        }
    }

    let total_active = active.len() + usize::from(include_search_tools);
    ToolSelectionPlan {
        active_tools: active,
        deferred_tools: deferred,
        include_search_tools,
        matched_skills: matched_skill_slugs.to_vec(),
        exceeded_hard_limit: total_active > PROVIDER_MAX_TOOL_SCHEMAS,
    }
}

/// Deterministic keyword search over deferred tools for `search_tools({ query })`.
pub fn search_deferred_tools(
    catalog: &[ToolDescriptor],
    deferred_names: &BTreeSet<String>,
    query: &str,
    limit: usize,
) -> Vec<ToolDescriptor> {
    let terms: Vec<String> = query
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty())
        .collect();
    let mut scored: Vec<(usize, &ToolDescriptor)> = catalog
        .iter()
        .filter(|t| deferred_names.contains(&t.name))
        .filter_map(|t| {
            let hay = format!("{} {} {}", t.name, t.app, t.summary).to_ascii_lowercase();
            let hits = terms
                .iter()
                .filter(|term| hay.contains(term.as_str()))
                .count();
            if hits > 0 || terms.is_empty() {
                Some((hits, t))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, t)| t.clone())
        .collect()
}

/// Metadata table for the 16 supported external AG-UI frameworks.
pub fn agui_framework_presets() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("langgraph", "LangGraph (Python)"),
        ("langgraph-ts", "LangGraph (TypeScript)"),
        ("mastra", "Mastra"),
        ("crewai", "CrewAI"),
        ("pydantic-ai", "PydanticAI"),
        ("claude-agent-sdk", "Claude Agent SDK"),
        ("openai-agents-sdk", "OpenAI Agents SDK"),
        ("llamaindex", "LlamaIndex"),
        ("agno", "Agno"),
        ("google-adk", "Google ADK"),
        ("antigravity", "Antigravity"),
        ("microsoft-agent-framework", "Microsoft Agent Framework"),
        ("strands", "AWS Strands"),
        ("strands-harness", "Strands Harness"),
        ("ag2", "AG2 (AutoGen)"),
        ("langroid", "Langroid"),
        ("byo-url", "Custom AG-UI Endpoint"),
    ])
}
