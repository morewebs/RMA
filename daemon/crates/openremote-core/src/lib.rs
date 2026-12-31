//! OpenRemote core domain: sessions, turns, events, decisions, receipts.
//!
//! The daemon-neutral vocabulary (the harness payload rides inside verbatim;
//! parity is about the options the user sees, not our data model):
//!
//! - **Harness** - an installed agent CLI the daemon can drive.
//! - **Session** - one conversation with one harness in one workspace.
//!   Daemon-generated UUID identity; the harness's own id is *data*
//!   (`harness_session_ref`), never identity. The console's UI word is *chat*.
//! - **Turn** - one prompt→result cycle; per-session monotonic.
//! - **Event** - append-only, per-session, monotonic `seq`; the console renders
//!   only from events.
//! - **Decision** - one concept, two kinds (approval | question). The daemon
//!   never invents answers. The App can close a decision before its turn
//!   ends, and a late answer gets an explicit error.
//! - **Receipt** - request dedup for every mutating call. Crash between
//!   `accepted` and a terminal state is surfaced as `unknown`; uncertain work
//!   is never resent.

pub mod address;
pub mod blobs;
pub mod connections;
pub mod events;
pub mod fsx;
pub mod ids;
pub mod model;
#[cfg(not(target_arch = "wasm32"))]
pub mod protected;
// The store is the desktop daemon's on-disk memory: paths, files and random
// ids. A browser peer only converts ids it already has, so this module is not
// part of the WebAssembly build.
#[cfg(not(target_arch = "wasm32"))]
pub mod store;

pub use connections::{
    APP_SOURCE, AppState, AppUse, Connection, ConnectionKind, ConnectionModel, ConnectionView,
    LastCheck, ModelChoice, ModelDefaults, ModelType, PluginModels, WireFormat, clean_key,
};
pub use events::{Event, EventPayload};
pub use ids::{DecisionId, DeviceId, MachineId, ProjectId, RuleId, SessionId};
pub use model::{
    ApprovedCommand, AutomationPriority, AutomationRule, AutomationRun, AutomationRunStatus,
    ChatLimit, ChatMessage, CodexInstall, CodexInstalls, CodexKind, ComposerInputContribution,
    Decision, DecisionKind, DecisionOption, DecisionState, EndpointAuthKind, EndpointModel,
    EndpointSecret, GlobalPluginRecord, Harness, HarnessHonors, ImageRef, InstallSpec,
    InstalledPlugin, IntegrationLevel, LOCAL_MARKETPLACE, LimitNext, Machine, MachineStatus,
    MachineView, MarketplaceRecord, MarketplaceSource, McpConnection, McpServerEntry, MediaRef,
    MessageRole, ModelEndpoint, ModelEndpointView, MovedTo, MovingTo, NextApp, Origin, ParentLink,
    PluginContributions, PluginHarnessRef, PluginPower, PluginRuntime, PluginScope, PluginSource,
    Project, QueuedMessage, RUN_LONGEST_MINUTES, RUN_QUIET_MINUTES, Receipt, ReceiptStatus,
    Session, SessionStatus, SettingField, SettingKind, SettingOption, Shown, TitleSource,
    ToolContribution, Trigger, TriggerKind, TurnOutcome, ViewContribution, endpoint_models_url,
    normalize_endpoint_base_url, normalize_endpoint_models_path, plugin_id,
    validate_endpoint_harness, validate_endpoint_name, validate_model_id,
};
// Same reason as mod store: the desktop's store type is not in a browser build.
#[cfg(not(target_arch = "wasm32"))]
pub use store::{STATE_SCHEMA_VERSION, Store, TrustPolicy};

/// The release of RMA this was built for. Every program of one release says the
/// same, so a device can tell that another one is behind.
pub const RELEASE: &str = env!("RMA_RELEASE");

/// The public key RMA's updates are signed with, as the app's own updater holds
/// it. Empty in a build made without it, which then takes no update.
pub const UPDATE_KEY: &str = env!("RMA_UPDATE_KEY");

/// This computer's name: COMPUTERNAME on Windows, HOSTNAME when it is
/// exported, else the kernel's own name. On Linux HOSTNAME is usually a shell
/// variable that never reaches child processes, so the environment alone
/// named every Linux computer "this-computer".
pub fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .or_else(|| {
            // A phone has no hostname command, and spawning one inside an
            // app process can hang the caller: the forked child that
            // never execs holds the vforked thread that asked. The phone
            // passes its own name (Build.MODEL) instead.
            #[cfg(any(target_os = "android", target_os = "ios"))]
            {
                None
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                std::process::Command::new("hostname")
                    .output()
                    .ok()
                    .and_then(|out| String::from_utf8(out.stdout).ok())
            }
        })
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "this-computer".to_string())
}

/// How much of a first line names a chat.
const TITLE_CHARS: usize = 44;

/// A chat's name until it has a better one: the first line of its first
/// prompt, at most 44 characters, cut where a word ends (the console's own
/// rule, `titleFrom`).
pub fn title_from(text: &str) -> String {
    let first = text.trim().lines().next().unwrap_or("");
    let chars: Vec<char> = first.chars().take(TITLE_CHARS + 1).collect();
    if chars.len() <= TITLE_CHARS {
        return first.to_string();
    }
    // One long word with no break in the last stretch is cut where it stands.
    let end = chars
        .iter()
        .rposition(|c| *c == ' ')
        .filter(|at| *at >= 24)
        .unwrap_or(TITLE_CHARS);
    let cut: String = chars[..end].iter().collect();
    format!("{}…", cut.trim_end().trim_end_matches([',', ';', ':']))
}

/// Whether `title` is only the start of `text`, by today's cut or by the one
/// that stopped inside a word.
pub fn title_is_from(title: &str, text: &str) -> bool {
    let whole = text.trim().lines().next().unwrap_or("");
    title == title_from(text)
        || title.strip_suffix('…').is_some_and(|cut| {
            let hard: String = whole.chars().take(TITLE_CHARS).collect();
            whole.chars().count() > TITLE_CHARS && cut == hard.trim_end()
        })
}

/// Compares two secrets in time that doesn't depend on where they differ.
pub fn same_secret(presented: &str, expected: &str) -> bool {
    let (a, b) = (presented.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A word that is about to become one argv element as a flag's value.
///
/// Two shapes are never a legitimate value. An empty word makes the harness
/// read the flag as value-less and take the following word instead, so the
/// caller's next argument becomes the value. A dash-leading word hands its
/// meaning to the harness's parser, and what such a parser picks up is another
/// flag. Either way a user's chosen word becomes part of the command line's
/// grammar instead of staying data. What the word may say is the harness's own
/// business (its model names, its effort tiers, its approval words); this
/// refuses only the shapes that can change what the command means.
pub fn validate_argv_word(word: &str) -> Result<(), String> {
    if word.trim().is_empty() {
        return Err("it is empty".to_string());
    }
    if word.starts_with('-') {
        return Err("it starts with a dash".to_string());
    }
    if word.contains('\0') {
        return Err("it contains a NUL".to_string());
    }
    Ok(())
}

/// Millis since the Unix epoch - the crate's clock surface, so tests can pin time.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_line_is_cut_where_a_word_ends() {
        assert_eq!(title_from("  short\nand more"), "short");
        let long = "please fix the failing login test now, supercalifragilistic";
        assert_eq!(title_from(long), "please fix the failing login test now…");
        let word = "a".repeat(60);
        assert_eq!(title_from(&word), format!("{}…", "a".repeat(44)));
        // The cut that stopped inside a word is still known for what it is.
        assert!(title_is_from(
            "please fix the failing login test now, super…",
            long
        ));
        assert!(title_is_from(&title_from(long), long));
        assert!(!title_is_from("Login test", long));
        assert!(!title_is_from("please…", long));
    }

    #[test]
    fn an_argv_word_may_not_be_a_flag_or_empty() {
        // Real words from every harness's own vocabulary stay welcome.
        assert!(validate_argv_word("sonnet").is_ok());
        assert!(validate_argv_word("claude-opus-4-5-20260301").is_ok());
        assert!(validate_argv_word("bypassPermissions").is_ok());
        assert!(validate_argv_word("xhigh").is_ok());
        // Shapes that make a parser read the word as the command's grammar.
        assert!(validate_argv_word("--dangerously-skip-permissions").is_err());
        assert!(validate_argv_word("-x").is_err());
        assert!(validate_argv_word("").is_err());
        assert!(validate_argv_word("   ").is_err());
        assert!(validate_argv_word("a\0b").is_err());
    }

    #[test]
    fn hostname_answers_quickly_and_never_empty() {
        // The Android hang: a `hostname` spawn that never execs held the
        // vforked caller forever (the daemon never came up). Every path,
        // mobile included, must answer fast with something. No length
        // cap here: a macOS runner's hostname is longer than 64 chars,
        // and the registry applies its own limit at registration.
        let started = std::time::Instant::now();
        let name = hostname();
        assert!(!name.is_empty());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "hostname took {:?}",
            started.elapsed()
        );
    }
}
