//! Local MCP policy enforcement: read-only mode, Cloud-MCP-compatible scopes,
//! domain allow/deny filters, device allowlists, and self-approval / self-control
//! recursion protection when an RMA-spawned harness inherits a global `rma-mcp`
//! config.

use std::collections::HashSet;

use crate::commands::{AccessKind, CommandMeta, Domain};
use crate::config::{ENV_CHAT_ID, ENV_RMA_CHAT_ID, EnvLookup};

/// Default MCP response size limit (128 KiB) to protect client context windows.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 128 * 1024;
pub const MIN_MAX_OUTPUT_BYTES: usize = 4 * 1024;
pub const MAX_MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

/// Every permission an app can be given, by the ids the daemon lists them
/// under (`openremote-daemon/src/features/mcp_apps`).
pub const PERMISSIONS: [&str; 10] = [
    "machines:read",
    "chats:read",
    "chats:create",
    "chats:prompt",
    "chats:control",
    "chats:permissions",
    "approvals:answer",
    "cli:read",
    "cli:write",
    "cli:control",
];

/// Optional MCP toolset groups promoted directly into `tools/list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toolset {
    Core,
    Bots,
    Automations,
    Plugins,
    Browser,
    Github,
    Ops,
}

impl Toolset {
    pub fn parse_list(raw: &str) -> Result<HashSet<Self>, String> {
        let mut out = HashSet::new();
        for part in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "core" => {
                    out.insert(Self::Core);
                }
                "bots" | "bot" => {
                    out.insert(Self::Bots);
                }
                "automations" | "automation" => {
                    out.insert(Self::Automations);
                }
                "plugins" | "plugin" | "skills" | "extend" => {
                    out.insert(Self::Plugins);
                }
                "browser" => {
                    out.insert(Self::Browser);
                }
                "github" | "gh" => {
                    out.insert(Self::Github);
                }
                "ops" | "projects" | "pairing" => {
                    out.insert(Self::Ops);
                }
                "all" => {
                    out.extend([
                        Self::Core,
                        Self::Bots,
                        Self::Automations,
                        Self::Plugins,
                        Self::Browser,
                        Self::Github,
                        Self::Ops,
                    ]);
                }
                other => {
                    return Err(format!(
                        "unknown toolset '{other}' (expected core, bots, automations, plugins, browser, github, ops, or all)"
                    ));
                }
            }
        }
        if out.is_empty() {
            out.insert(Self::Core);
        }
        Ok(out)
    }
}

/// Active policy governing one `rma-mcp` stdio server instance.
#[derive(Clone, Debug)]
pub struct McpPolicy {
    pub read_only: bool,
    pub scopes: Option<HashSet<String>>,
    /// What the setup asked for and the user did not allow, once they answered.
    pub withheld: HashSet<String>,
    pub allow_domains: Option<HashSet<Domain>>,
    pub deny_domains: HashSet<Domain>,
    pub allow_devices: Option<HashSet<String>>,
    /// Chat ID detected from `RMA_CHAT_ID` / `OPENREMOTE_CHAT_ID` when `rma-mcp`
    /// is launched inside an RMA-managed agent harness.
    pub caller_chat_id: Option<String>,
    /// Explicitly allow a chat inside RMA to control/approve itself (default false).
    pub allow_self_control: bool,
    pub max_output_bytes: usize,
    pub toolsets: HashSet<Toolset>,
}

impl Default for McpPolicy {
    fn default() -> Self {
        let mut toolsets = HashSet::new();
        toolsets.insert(Toolset::Core);
        Self {
            read_only: false,
            scopes: None,
            withheld: HashSet::new(),
            allow_domains: None,
            deny_domains: HashSet::new(),
            allow_devices: None,
            caller_chat_id: None,
            allow_self_control: false,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            toolsets,
        }
    }
}

impl McpPolicy {
    /// Populate `caller_chat_id` from environment so self-recursion protection
    /// activates automatically whenever an RMA-managed harness spawns `rma-mcp`.
    pub fn with_env_caller(mut self, env: &EnvLookup) -> Self {
        self.caller_chat_id = env.get_first(&[ENV_RMA_CHAT_ID, ENV_CHAT_ID]);
        self
    }

    pub fn has_scope(&self, scope: &str) -> bool {
        match &self.scopes {
            None => true,
            Some(set) => set.contains("all") || set.contains(scope),
        }
    }

    /// Whether the setup leaves room for `permission`: what the app asks the
    /// user for. Flags from before `chats:permissions` existed carry it with
    /// everything that could already set a mode.
    fn asks_for(&self, permission: &str) -> bool {
        if self.read_only && !permission.ends_with(":read") {
            return false;
        }
        let named = self.has_scope(permission)
            || (permission == "chats:permissions"
                && ["chats:create", "chats:control", "cli:write"]
                    .iter()
                    .any(|scope| self.has_scope(scope)));
        let any = |domains: &[Domain]| domains.iter().any(|d| self.allows_domain(*d));
        named
            && match permission {
                "chats:read" | "chats:create" | "chats:prompt" | "chats:control" => {
                    any(&[Domain::Chats, Domain::Teams, Domain::Api])
                }
                "approvals:answer" => any(&[Domain::Approvals, Domain::Api]),
                _ => true,
            }
    }

    pub fn asked(&self) -> Vec<&'static str> {
        PERMISSIONS
            .into_iter()
            .filter(|permission| self.asks_for(permission))
            .collect()
    }

    /// This policy with only what the user granted of what it asked for.
    pub fn granted(&self, granted: &[&str]) -> Self {
        let (kept, withheld): (Vec<_>, Vec<_>) = self
            .asked()
            .into_iter()
            .partition(|permission| granted.contains(permission));
        let owned = |list: Vec<&str>| list.into_iter().map(String::from).collect();
        Self {
            scopes: Some(owned(kept)),
            withheld: owned(withheld),
            ..self.clone()
        }
    }

    /// Refuses, in words the agent can pass on, what `scope` is needed for.
    pub fn needs(&self, scope: &str) -> Result<(), String> {
        if self.has_scope(scope) {
            return Ok(());
        }
        if self.withheld.contains(scope) {
            return Err(format!(
                "the user has not given this app the '{scope}' permission. They can turn it on in RMA under Settings > Connected apps"
            ));
        }
        Err(format!(
            "this rma-mcp instance does not have the '{scope}' scope enabled"
        ))
    }

    pub fn allows_domain(&self, domain: Domain) -> bool {
        if self.deny_domains.contains(&domain) {
            return false;
        }
        match &self.allow_domains {
            None => true,
            Some(set) => set.contains(&domain),
        }
    }

    /// Enforce policy for any `rma-cli` command metadata (shared by Tier-1 tools
    /// and `rma_cli_exec`).
    pub fn check_command(
        &self,
        meta: &CommandMeta,
        resolved_chat_id: Option<&str>,
    ) -> Result<(), String> {
        if !self.allows_domain(meta.domain) {
            return Err(format!(
                "domain '{}' is disallowed by this rma-mcp policy",
                meta.domain.as_str()
            ));
        }

        if self.read_only && meta.access.is_mutating() {
            return Err(format!(
                "rma-mcp is running in --read-only mode (blocked {} operation in '{}')",
                access_label(meta.access),
                meta.domain.as_str()
            ));
        }

        self.needs(required_scope_for(meta))?;

        // Self-recursion guard: prevent a chat running inside RMA from approving
        // its own tool requests or mutating/controlling itself unless opted in.
        if !self.allow_self_control && meta.access.is_mutating() {
            if let Some(caller) = self.caller_chat_id.as_deref() {
                let target = resolved_chat_id.or(meta.target_chat.as_deref());
                if target.is_some_and(|t| same_chat_ref(caller, t)) {
                    return Err(
                        "self-recursion guard: an RMA-managed chat cannot mutate or control its own session through rma-mcp (pass --allow-self-control to override)"
                            .to_string(),
                    );
                }
            }
        }

        Ok(())
    }

    /// Guard specifically against answering a pending approval belonging to the
    /// caller's own RMA chat.
    pub fn check_approval_target(&self, decision_session_id: Option<&str>) -> Result<(), String> {
        if self.read_only {
            return Err("rma-mcp is running in --read-only mode".into());
        }
        self.needs("approvals:answer")?;
        if !self.allows_domain(Domain::Approvals) {
            return Err("domain 'approvals' is disallowed by this rma-mcp policy".into());
        }
        if !self.allow_self_control {
            if let Some(caller) = self.caller_chat_id.as_deref() {
                if decision_session_id.is_some_and(|sid| same_chat_ref(caller, sid)) {
                    return Err(
                        "self-approval guard: an RMA-managed chat cannot answer its own pending tool approval or question"
                            .to_string(),
                    );
                }
                if decision_session_id.is_none() {
                    return Err(
                        "self-approval guard: refusing to answer decision without verified owning chat while running inside an RMA-managed chat"
                            .to_string(),
                    );
                }
            }
        }
        Ok(())
    }

    /// Enforce `--allow-devices` when targeting local or remote Cloud devices.
    pub fn check_device(&self, resolved_device_id: Option<&str>) -> Result<(), String> {
        let Some(allowed) = &self.allow_devices else {
            return Ok(());
        };
        let key = resolved_device_id.unwrap_or("local");
        if allowed.contains(key) || (resolved_device_id.is_none() && allowed.contains("this")) {
            Ok(())
        } else {
            Err(format!(
                "device '{key}' is not in this rma-mcp instance's --allow-devices list"
            ))
        }
    }
}

fn access_label(access: AccessKind) -> &'static str {
    match access {
        AccessKind::Read => "read",
        AccessKind::Write => "write",
        AccessKind::Control => "control",
        AccessKind::Approval => "approval",
    }
}

fn required_scope_for(meta: &CommandMeta) -> &'static str {
    if let Some(scope) = meta.scope {
        return scope;
    }
    match (meta.domain, meta.access) {
        (
            Domain::Devices | Domain::Machines | Domain::Apps | Domain::Projects | Domain::System,
            AccessKind::Read,
        ) => "machines:read",
        (Domain::Chats, AccessKind::Read) => "chats:read",
        (Domain::Chats, AccessKind::Write) => "chats:prompt",
        (Domain::Chats, AccessKind::Control) => "chats:control",
        (Domain::Approvals, AccessKind::Read) => "chats:read",
        (Domain::Approvals, AccessKind::Approval | AccessKind::Write | AccessKind::Control) => {
            "approvals:answer"
        }
        (_, AccessKind::Read) => "cli:read",
        (_, AccessKind::Write) => "cli:write",
        (_, AccessKind::Control | AccessKind::Approval) => "cli:control",
    }
}

fn same_chat_ref(caller: &str, target: &str) -> bool {
    let c = caller.trim().to_ascii_lowercase();
    let t = target.trim().to_ascii_lowercase();
    if c.is_empty() || t.is_empty() {
        return false;
    }
    c == t || (t.len() >= 4 && c.starts_with(&t)) || (c.len() >= 4 && t.starts_with(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_and_the_setup_each_narrow_what_an_app_may_do() {
        let flags = |list: &[&str]| McpPolicy {
            scopes: Some(list.iter().map(ToString::to_string).collect()),
            ..Default::default()
        };
        // Nothing narrowed: it asks for everything.
        assert_eq!(McpPolicy::default().asked(), PERMISSIONS);
        // Flags from before the permission for modes existed still offer it.
        assert_eq!(
            flags(&["chats:read", "chats:create"]).asked(),
            ["chats:read", "chats:create", "chats:permissions"]
        );
        assert_eq!(
            McpPolicy {
                read_only: true,
                ..Default::default()
            }
            .asked(),
            ["machines:read", "chats:read", "cli:read"]
        );

        let policy = flags(&["chats:read", "chats:create"]).granted(&["chats:read", "cli:write"]);
        assert!(policy.needs("chats:read").is_ok());
        let held = policy.needs("chats:permissions").unwrap_err();
        assert!(held.contains("Settings > Connected apps"), "{held}");
        // Granted, but never asked for by this setup.
        let never = policy.needs("cli:write").unwrap_err();
        assert!(never.contains("scope enabled"), "{never}");
    }

    #[test]
    fn read_only_blocks_writes_and_allows_reads() {
        let policy = McpPolicy {
            read_only: true,
            ..Default::default()
        };
        assert!(
            policy
                .check_command(&CommandMeta::new(Domain::Chats, AccessKind::Read), None)
                .is_ok()
        );
        assert!(
            policy
                .check_command(&CommandMeta::new(Domain::Chats, AccessKind::Write), None)
                .is_err()
        );
        assert!(
            policy
                .check_command(&CommandMeta::new(Domain::Api, AccessKind::Control), None)
                .is_err()
        );
    }

    #[test]
    fn self_recursion_guard_blocks_own_chat_approval_and_control() {
        let env =
            EnvLookup::from_pairs([(ENV_RMA_CHAT_ID, "1111aaaa-0000-0000-0000-000000000001")]);
        let policy = McpPolicy::default().with_env_caller(&env);

        // Self-approval blocked.
        assert!(
            policy
                .check_approval_target(Some("1111aaaa-0000-0000-0000-000000000001"))
                .is_err()
        );
        // Unknown owner blocked inside RMA chat.
        assert!(policy.check_approval_target(None).is_err());
        // Another chat's approval allowed.
        assert!(
            policy
                .check_approval_target(Some("2222bbbb-0000-0000-0000-000000000002"))
                .is_ok()
        );
        // Self-control via prefix blocked.
        let meta =
            CommandMeta::new(Domain::Chats, AccessKind::Control).with_chat(Some("1111aaaa".into()));
        assert!(policy.check_command(&meta, None).is_err());
        // Reading own chat is still allowed.
        let read_meta =
            CommandMeta::new(Domain::Chats, AccessKind::Read).with_chat(Some("1111aaaa".into()));
        assert!(policy.check_command(&read_meta, None).is_ok());
    }
}
