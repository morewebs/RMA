use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{DecisionId, MachineId, ProjectId, RuleId, SessionId};

/// Canonical OpenRemote permission mode ids exposed across every App.
pub const PERMISSION_MANUAL: &str = "manual";
pub const PERMISSION_ACCEPT_EDITS: &str = "accept_edits";
pub const PERMISSION_PLAN: &str = "plan";
pub const PERMISSION_AUTO: &str = "auto";
pub const PERMISSION_BYPASS: &str = "bypass_permissions";

/// A permission mode exposed in OpenRemote's pickers, with label and optional
/// short description.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct PermissionWord {
    /// Mode identifier sent on the wire (e.g. `manual`, `accept_edits`, `plan`,
    /// `auto`, `bypass_permissions`, or a plugin manifest word).
    #[serde(rename = "w")]
    pub word: String,
    /// Human label shown in pickers.
    #[serde(rename = "l")]
    pub label: String,
    /// Short description shown below the label in pickers.
    #[serde(rename = "d", default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A native agent mode, not one of RMA's approval policies.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native: bool,
    /// This App accepts Plan combined with its listed approval policies.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan_toggle: bool,
}

impl PermissionWord {
    #[must_use]
    pub fn new(word: &str, label: &str) -> Self {
        Self {
            word: word.into(),
            label: label.into(),
            description: None,
            native: false,
            plan_toggle: false,
        }
    }

    #[must_use]
    pub fn described(word: &str, label: &str, description: &str) -> Self {
        Self {
            word: word.into(),
            label: label.into(),
            description: Some(description.into()),
            native: false,
            plan_toggle: false,
        }
    }

    #[must_use]
    pub fn native(word: &str, label: &str) -> Self {
        Self {
            native: true,
            ..Self::new(word, label)
        }
    }
}

/// The canonical OpenRemote permission modes in display order.
/// Apps with an AI-reviewed Auto mode (per-command risk review) include `Auto`.
#[must_use]
pub fn canonical_permission_modes(include_auto: bool) -> Vec<PermissionWord> {
    let mut modes = vec![
        PermissionWord::described(
            PERMISSION_MANUAL,
            "Manual",
            "Always ask before making changes",
        ),
        PermissionWord::described(
            PERMISSION_ACCEPT_EDITS,
            "Accept edits",
            "Automatically accept all file edits",
        ),
        PermissionWord {
            plan_toggle: true,
            ..PermissionWord::described(
                PERMISSION_PLAN,
                "Plan",
                "Create a plan before making changes",
            )
        },
    ];
    if include_auto {
        modes.push(PermissionWord::described(
            PERMISSION_AUTO,
            "Auto",
            "Let AI review permissions per command",
        ));
    }
    modes.push(PermissionWord::described(
        PERMISSION_BYPASS,
        "Bypass permissions",
        "Accepts all permissions",
    ));
    modes
}

/// Keep the base choice in the existing session word across restarts. Never
/// treat a planning session as its (potentially more permissive) base.
#[must_use]
pub fn plan_base(word: &str) -> Option<&str> {
    word.strip_prefix("plan+").filter(|base| {
        matches!(
            *base,
            PERMISSION_MANUAL | PERMISSION_ACCEPT_EDITS | PERMISSION_AUTO | PERMISSION_BYPASS
        )
    })
}

/// Translate any canonical or native App permission word into its canonical
/// OpenRemote permission id. Returns `None` for unrecognized custom words.
#[must_use]
pub fn normalize_canonical_permission(word: &str) -> Option<&'static str> {
    if plan_base(word.trim()).is_some() {
        return Some(PERMISSION_PLAN);
    }
    match word.trim().to_ascii_lowercase().as_str() {
        "manual" | "default" | "untrusted" | "on-failure" | "on_failure" | "ask" | "ask-first"
        | "ask_first" | "ask_for_approval" => Some(PERMISSION_MANUAL),
        "accept_edits" | "accept-edits" | "acceptedits" | "apply_edits" | "apply-edits"
        | "on-request" | "on_request" => Some(PERMISSION_ACCEPT_EDITS),
        "plan" | "plan_only" | "plan-only" | "read-only" | "read_only" | "readonly" => {
            Some(PERMISSION_PLAN)
        }
        "auto" | "auto_review" | "auto-review" | "auto-approve" | "auto_approve" => {
            Some(PERMISSION_AUTO)
        }
        "bypass_permissions" | "bypass-permissions" | "bypasspermissions" | "bypass" | "never"
        | "dontask" | "dont_ask" | "dont-ask" | "full_access" | "full-access"
        | "danger-full-access" | "yolo" => Some(PERMISSION_BYPASS),
        _ => None,
    }
}

/// What a harness's driver actually reads, in the console's control terms.
/// Absence of a control used to be the only signal; this says which fields
/// the driver honors, so a capability can be stated rather than inferred.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub struct HarnessHonors {
    pub effort: bool,
    pub fast: bool,
    pub mcp: bool,
    pub plugins: bool,
    pub tools: bool,
    pub attachments: bool,
    /// Its commands and file edits can be kept to one folder on this
    /// computer, by the system and not by its word.
    #[serde(default)]
    pub folder_limit: bool,
    /// It writes a chat's title when asked.
    #[serde(default)]
    pub titles: bool,
}

/// How a person signs an App's added account in.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AccountSignIn {
    /// Codex's own methods, listed in the row's `sign_in_methods`.
    Codex,
    /// A page to open. Nothing has to be brought back.
    Page,
    /// A page to open, whose code or address may have to be pasted back.
    Paste,
    /// The App opens its page itself.
    OwnPage,
    /// A key instead of a login.
    Key,
}

/// What to ask for when an App's accounts take a key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct AccountKeyForm {
    pub label: String,
    pub help_url: Option<String>,
    /// One more value the App can take with the key, such as a team.
    pub extra: Option<AccountKeyExtra>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct AccountKeyExtra {
    pub label: String,
    pub required: bool,
}

/// Why it is not certain yet that the installed App can have added accounts.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AccountCheck {
    /// The App is about to be asked.
    Pending,
    /// The App was asked and gave no answer. Signing in may still work.
    Unanswered,
}

/// What an App can do with accounts of its own on this machine.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct HarnessAccounts {
    pub supported: bool,
    /// What the person should know before signing in to an added account.
    pub caution: Option<String>,
    /// Why the installed version cannot have them, when it cannot.
    pub reason: Option<String>,
    pub sign_in: AccountSignIn,
    pub key: Option<AccountKeyForm>,
    /// Whether a reconnect can be checked to be the same account.
    pub identity_checked: bool,
    /// Whether every added account has its own model list.
    pub models: bool,
    /// Whether added accounts report their limits.
    pub usage: bool,
    /// Absent once the App has answered, and for Apps that need no asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<AccountCheck>,
}

/// Where a Codex comes from. Both kinds share one sign-in and one history.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum CodexKind {
    /// Part of the ChatGPT desktop app, and updated with it.
    DesktopApp,
    /// The Codex CLI, installed on its own.
    Cli,
}

/// One Codex on this machine.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct CodexInstall {
    pub kind: CodexKind,
    pub version: Option<String>,
    /// The one new chats start on.
    pub in_use: bool,
    /// Why it cannot be used, when it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// The Codexes to choose from on a machine that has the ChatGPT app.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct CodexInstalls {
    /// What the user chose. It is not in use while it is missing or cannot
    /// start. `None`: RMA picks.
    pub chosen: Option<CodexKind>,
    pub found: Vec<CodexInstall>,
}

/// An installed agent CLI the daemon can drive (`claude`, `codex`, …).
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Harness {
    /// Harness id, e.g. `claude`.
    pub id: String,
    /// Human name as the harness itself spells it, e.g. `Claude Code`.
    pub name: String,
    /// The plugin that provides this harness, as `name@marketplace` - how a
    /// plugin's harness says where it came from. `None` for the built-in six.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// A plugin harness's own mark, as an image data URL. `None` shows the
    /// console's mark for the id, or the generic one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_data_url: Option<String>,
    /// Why this harness cannot be used, when it cannot: its driver or CLI is
    /// missing, or its plugin speaks a version this OpenRemote does not.
    /// `None` on a usable harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Resolved executable path, when one was found.
    pub path: Option<String>,
    /// `claude --version` output, when probed.
    pub version: Option<String>,
    pub available: bool,
    /// The user has its built-in plugin on (Plugins). Off hides the
    /// harness from every picker; its chats keep working.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The harness's own fast mode is usable at this version (claude
    /// `fastMode` headless ≥ 2.1.205, codex service tier `fast` ≥ 0.110.0).
    #[serde(default)]
    pub fast_supported: bool,
    /// Whether the App's guesses at the user's next message are on here.
    /// `None`: this App, or this version of it, has none to give.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_suggestions: Option<bool>,
    /// What this driver actually honors. A missing object means an older
    /// daemon did not say, which is unknown rather than false.
    #[serde(default)]
    pub honors: HarnessHonors,
    /// Whether this CLI is signed in, in its own words. `None` means this
    /// harness has no status command we can ask - the row stays Ready or
    /// Missing, never a guessed sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_in: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub app_accounts_supported: bool,
    /// Added accounts, for every App that can have them. Absent for the
    /// others. `app_accounts_supported` stays what older consoles read, and
    /// is only ever true for Codex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_accounts: Option<HarnessAccounts>,
    /// Codex, where the ChatGPT app has one as well: which of them to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_installs: Option<CodexInstalls>,
    /// Running on an API key, with no browser login. The chat can start;
    /// sign-in stays optional.
    #[serde(default)]
    pub using_api_key: bool,
    /// The model a fresh chat on this harness will run, from the harness's
    /// own config - its words. The wire's first-turn truth replaces it.
    /// `None` when the harness says nothing pre-send (slot reserved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// The harness's own effort word that rides with `default_model`
    /// (grok's `default_reasoning_effort`), when one was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// Whether this harness can run a chat through a user-configured
    /// custom endpoint. False hides custom-model controls for it.
    #[serde(default)]
    pub custom_endpoint_supported: bool,
    /// The permission words the harness's own CLI takes (claude
    /// `--permission-mode`, codex `approvalPolicy`, grok
    /// `--permission-mode`) - its vocabulary, so the console's picker
    /// offers only what the harness understands. Empty where the
    /// harness has no enumerable words (agy, pi, opencode): no picker,
    /// no dead UI. Each word carries a human label the console shows
    /// instead of the raw CLI flag.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permission_modes: Vec<PermissionWord>,
    /// The word the harness runs when none is picked - its own default
    /// (claude `default`, codex `on-request`), `None` where the harness
    /// has no words at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_permission: Option<String>,
    /// When this harness's model list was captured from the harness itself,
    /// in milliseconds since the epoch. `None` means the list is the
    /// manifest's shipped one and has never been measured on this machine;
    /// the console shows the age so a stale list is visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_captured_at: Option<u64>,
    /// Whether this harness's driver can change the model on a running chat.
    /// False keeps today's behaviour: the change is stored and the chat is
    /// restarted onto it.
    #[serde(default)]
    pub settings_live: bool,
    /// Latest known stable upstream release version for this App, when checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// True when `latest_version` is strictly newer than `version` (semver).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub update_available: bool,
    /// True while an update is currently running for this App on this machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub updating: bool,
    /// The command OpenRemote runs to update this App, when supported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_command: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Starting,
    Working,
    Waiting,
    Idle,
    Stopped,
    Failed,
}

impl SessionStatus {
    /// True while a harness process is attached to the session. `idle` is
    /// alive - the process persists between turns; only `stopped`/`failed`
    /// end it (resume spawns a new one).
    pub fn is_alive(self) -> bool {
        matches!(
            self,
            SessionStatus::Starting
                | SessionStatus::Working
                | SessionStatus::Waiting
                | SessionStatus::Idle
        )
    }
}

/// A write-only endpoint credential. The value persists in the owner's
/// private store and is resolved into a harness child process only; it is
/// never part of an API view, event, receipt, or error. Debug is redacted
/// so a stray log cannot carry the secret.
#[derive(Clone, Serialize, Deserialize)]
pub struct EndpointSecret(String);

impl EndpointSecret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The secret, for endpoint probing and harness-child injection only.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for EndpointSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EndpointSecret([redacted])")
    }
}

/// How an endpoint expects its credential: bearer token, API key, or an
/// explicitly keyless local endpoint.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum EndpointAuthKind {
    Bearer,
    ApiKey,
    None,
}

/// One user-configured custom model endpoint on this machine. The record
/// is machine-local: a chat created here resolves it here, and the
/// secret never leaves this machine through OpenRemote views or events.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ModelEndpoint {
    pub id: String,
    pub harness: String,
    pub name: String,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    pub auth_kind: EndpointAuthKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<EndpointSecret>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A model endpoint as the console may see it: metadata only. The secret
/// is replaced by `has_key`; no API response carries key material.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ModelEndpointView {
    pub id: String,
    pub harness: String,
    pub name: String,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    pub auth_kind: EndpointAuthKind,
    pub has_key: bool,
    pub enabled: bool,
    pub is_default: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One model reported by a custom endpoint, with its endpoint attached so
/// the console can group custom rows without guessing their identity.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct EndpointModel {
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// The harnesses that may use a custom endpoint record. Codex and Grok
/// records can be stored, but execution stays gated until a verified
/// per-chat override path exists for that harness.
pub fn validate_endpoint_harness(harness: &str) -> Result<(), String> {
    match harness {
        "claude" | "codex" | "grok" => Ok(()),
        _ => Err(format!(
            "custom endpoints support claude, codex, and grok - not '{harness}'"
        )),
    }
}

pub fn validate_endpoint_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("name a custom endpoint".to_string());
    }
    if trimmed.chars().count() > 120 {
        return Err("keep the endpoint name to 120 characters".to_string());
    }
    Ok(())
}

pub fn validate_model_id(model: &str) -> Result<(), String> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return Err("name a custom model id".to_string());
    }
    if trimmed.chars().count() > 256 {
        return Err("keep the custom model id to 256 characters".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("the custom model id must not contain control characters".to_string());
    }
    Ok(())
}

/// Clean a user-entered server address (see [`crate::address`]). Local loopback
/// and LAN hosts are allowed: custom endpoints are often a model server on this
/// machine or network.
pub fn normalize_endpoint_base_url(raw: &str) -> Result<String, String> {
    crate::address::clean(raw).map_err(|error| error.to_string())
}

/// Normalize an optional model-list path override: an absolute HTTP(S)
/// URL, or a relative path without whitespace, control characters, or
/// parent-directory escapes.
pub fn normalize_endpoint_models_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("name a model-list path override or leave it empty".to_string());
    }
    if trimmed.chars().count() > 512 {
        return Err("keep the model-list override to 512 characters".to_string());
    }
    if trimmed.chars().any(char::is_control) || trimmed.chars().any(char::is_whitespace) {
        return Err("the model-list override must not contain whitespace".to_string());
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return crate::address::listing_address(trimmed).map_err(|error| error.to_string());
    }
    if trimmed.split('/').any(|segment| segment == "..") {
        return Err("the model-list override must not escape its base URL".to_string());
    }
    Ok(trimmed.trim_matches('/').to_string())
}

/// The model-list URL for an endpoint: an explicit override when the gateway
/// uses one, else the usual place.
pub fn endpoint_models_url(base_url: &str, models_path: Option<&str>) -> Result<String, String> {
    crate::address::models_url(base_url, models_path).map_err(|error| error.to_string())
}

impl ModelEndpoint {
    pub fn view(&self) -> ModelEndpointView {
        ModelEndpointView {
            id: self.id.clone(),
            harness: self.harness.clone(),
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            models_path: self.models_path.clone(),
            default_model: self.default_model.clone(),
            auth_kind: self.auth_kind,
            has_key: self.key.as_ref().is_some_and(|key| !key.is_empty()),
            enabled: self.enabled,
            is_default: self.is_default,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// The App a chat goes on with after the running reply, and the model there.
/// The chat's own App with another model is a change of model alone.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct NextApp {
    pub harness: String,
    /// The model connection; none for the App's own models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_id: Option<String>,
    /// None leaves the model to the App.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The added account there; none for the App's existing sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_account_id: Option<String>,
}

/// One conversation with one harness in one workspace.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Session {
    pub id: SessionId,
    pub harness: String,
    /// The provider account selected on the executor. None uses the App's usual configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_account_id: Option<String>,
    /// The folder the chat runs in - absent when it belongs to no project
    /// (it then spawns in the home folder). Absolute, validated at create
    /// time; the harness's own resolution replaces nothing here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<PathBuf>,
    pub status: SessionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A custom model endpoint this chat runs through. None means the
    /// harness's own provider; Some names a machine-local endpoint record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_id: Option<String>,
    /// The harness's own effort word for this chat, when one was chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// The harness's own conversation id (`session_id` on the wire) - data, never identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_session_ref: Option<String>,
    pub created_at: i64,
    /// Moves with almost every event, so it says that a chat changed and
    /// never who acted.
    pub updated_at: i64,
    /// When the user last sent this chat a message. A message that waited in
    /// the queue counts from when it was written, not from when it went in.
    /// None: nothing was sent since the daemon began to keep this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prompt_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Next turn number to hand out (per-session monotonic).
    #[serde(default)]
    pub next_turn: u64,
    /// The chat runs the harness's own fast mode (claude `fastMode`, codex
    /// service tier `fast`) - its speed tier, not a model.
    #[serde(default)]
    pub fast: bool,
    /// Tools the harness granted for the rest of this session, in its own
    /// vocabulary (codex `acceptForSession`, opencode `always`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved_tools: Vec<String>,
    /// The device that runs a chat synced to the user's other devices
    /// (Cloud). None: a private chat that never leaves this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executor: Option<crate::ids::DeviceId>,
    /// The first line of the first prompt, so a chat has a name on every
    /// device without replaying its log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where `title` came from. None: there is no title, or an RMA that did
    /// not keep this wrote it ([`crate::Store::title_source`] tells).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_source: Option<TitleSource>,
    /// Messages waiting for the running turn to end, oldest first. Only
    /// `queue.changed` writes these two fields - a `session.updated`
    /// carries them but never changes them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<QueuedMessage>,
    /// An interrupt, a stop, or a failure holds the queue until the user
    /// resumes it (or steers one message out of it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_paused: bool,
    /// The other chats the user pointed this one at with @ - the only ones
    /// its agent may read through OpenRemote's read-a-chat tool.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentioned_chats: Vec<SessionId>,
    /// Who started this chat, when another chat's agent did: it is a worker
    /// in that chat's team. Set when the chat is created and never changed,
    /// so a copy on another device shows the same tree. A device that
    /// predates teams ignores it and shows the chat on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ParentLink>,
    /// The chat switched Apps or moved somewhere its native conversation
    /// cannot follow. Its next start opens a fresh conversation, and
    /// its next plain message carries the chat's messages before this seq,
    /// condensed and marked as context. Cleared once that message is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry_transcript: Option<u64>,
    /// What the user picked while a reply was running: the chat moves to it
    /// when that reply ends, before its next message is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_app: Option<NextApp>,
    /// Local bot id when this chat was started for an RMA Bot. None for normal
    /// chats (which never receive a bot brief or bot MCP tools).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    /// Additional participating Bot ids for multi-Bot Group Conversations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participant_bot_ids: Vec<String>,
    /// Bot brief execution mode (`"interactive" | "look_around" | "memory_upkeep"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_mode: Option<String>,
    /// What started a chat when no person did: `"routine"`, `"handoff"` or
    /// `"webhook"` for a bot's, `"automation"` for a run of a rule. None when a
    /// person started it, and on a chat made before this was kept. Free text,
    /// so an older RMA still reads a chat a newer one started in some other
    /// way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<String>,
    /// The rule, when `started_by` is `"automation"`: a rule keeps only its
    /// latest runs, and an older chat still finds its way back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<RuleId>,
    /// Source assistant when imported from an external history export
    /// (`"chatgpt" | "claude" | "grok"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<String>,
    /// Whether the conversation is pinned in the sidebar.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The App's limit that stopped this chat, until a turn completes again or
    /// the chat goes on in another App.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<ChatLimit>,
    /// The chat goes on on another machine, in a chat of its own there. This
    /// one is kept to be read, and takes nothing more until that is undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<MovedTo>,
    /// The chat is on its way to another machine, and takes nothing meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving_to: Option<MovingTo>,
}

/// A move to another machine that has not ended.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct MovingTo {
    pub device: crate::ids::DeviceId,
    /// The chat it becomes there, from the moment it may exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<SessionId>,
}

/// Where a chat that moved to another machine goes on.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct MovedTo {
    pub device: crate::ids::DeviceId,
    pub chat: SessionId,
}

/// Where a chat's name came from. A later one here outranks an earlier one:
/// an App's title replaces the first message, and never a name someone chose.
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TitleSource {
    /// The start of the first message, until there is something better.
    FirstMessage,
    /// The App wrote it.
    App,
    /// Chosen: typed by the user, or given to the chat when it was made.
    User,
}

/// A plan limit a chat ran into.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ChatLimit {
    pub harness: String,
    /// The added account it is a limit of; none for the App's own sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_account_id: Option<String>,
    /// When it resets. None: the App did not say, and neither did its plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<i64>,
    pub since: i64,
    /// The limit held messages that were waiting, so they go on with the chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held_queue: bool,
    /// What RMA does by itself, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<LimitNext>,
}

/// The message RMA sends to go on after a limit.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct LimitNext {
    pub at: i64,
    pub text: String,
    /// The limit rule that chose it. None: the user did, for this chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// Where a team member stands: the chat that started it, how many steps
/// below the user's own chat it is, and the brief it was given.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ParentLink {
    /// The chat whose agent started this one.
    pub chat: SessionId,
    /// The user's own chat is depth 0, its workers 1, theirs 2.
    pub depth: u32,
    /// What it is to its parent (`worker`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The first 200 characters of the brief, so a copy of the chat on
    /// another device says what it was for without replaying the log.
    pub brief: String,
    pub spawned_at: i64,
    /// Caller-supplied idempotency key so retries never launch duplicate workers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_id: Option<String>,
    /// Workspace mode for this worker (`"inherit"` or `"worktree"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_mode: Option<String>,
    /// Git branch created when isolated in a linked worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_branch: Option<String>,
    /// Base commit SHA the isolated worktree branched from (for clean diffs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_base: Option<String>,
    /// Main repository root for linked worktree cleanup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_repo: Option<PathBuf>,
    /// The machine `chat` runs on, for a worker started on another one. The
    /// worktree above is then on the worker's own machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<crate::ids::DeviceId>,
}

/// A message that did not come from the user: another agent in the same
/// team sent it. The chat shows who; the harness is told in words it can
/// not mistake for the user's.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Origin {
    /// `agent` is the only kind there is.
    pub kind: String,
    /// The chat that sent it, and its name when it did.
    pub chat: SessionId,
    pub title: String,
    /// A worker's report to its lead: its final report when a turn ends,
    /// or a note it sent mid-way. Either replaces the same worker's earlier
    /// notes still waiting to be read. Final reports stay side by side: each
    /// is the result of another task.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// A report that is a mid-way note, not the end of a turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub note: bool,
    /// The message of the worker's a report was made from, as a read of its
    /// chat numbers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<usize>,
}

/// One message in a chat's queue: sent on its own when the turn before it
/// ends, or steered into the running turn by hand.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    pub at: i64,
    /// Set when another agent sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// The email of the teammate who wrote it, as on [`ChatMessage`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Its pictures, already in the blob store: the queue holds where they
    /// are, never their bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRef>,
}

/// One computer that can run agent chats. The daemon's own machine is
/// always present and online; others wait until their agent checks in
/// (the check-in protocol is the next machines pass).
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum MachineStatus {
    Online,
    Offline,
    Waiting,
}

/// One computer you own - the console's *machine*.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Machine {
    pub id: MachineId,
    /// Hostname slug, as it shows in the grid.
    pub name: String,
    /// `windows` / `macos` / `linux` - the daemon's own OS for this
    /// machine; the OS picked at add time for a waiting one.
    pub platform: String,
    pub status: MachineStatus,
    /// The daemon's own machine - always online, never removable.
    #[serde(default)]
    pub this_machine: bool,
    /// Enrollment credential for the future check-in (waiting machines).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrollment_token: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
}

/// A harness this machine can install through its owner's own installer -
/// the command is shown verbatim and is what runs.
#[derive(Clone, Serialize, Debug)]
pub struct InstallSpec {
    pub harness_id: String,
    pub name: String,
    /// The command that installs it, shown verbatim.
    pub command: String,
    /// `official` (the owner's install script) or `release` (the owner's
    /// release artifact, unpacked by OpenRemote where no script exists).
    pub source: String,
    /// Plain words beside the command when it does more than it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The harness needs a runtime this machine doesn't have yet (pi on
    /// Node.js); the install waits for the human's go-ahead to set it up.
    pub needs_runtime: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub installing: bool,
}

/// Public connection settings. Header and environment values live separately.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct McpConnection {
    pub transport: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub timeout_ms: u64,
    pub protocol: Option<String>,
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub share: bool,
    #[serde(default)]
    pub publish: bool,
}

/// One MCP server the user set up on a machine (Settings > MCP servers) -
/// a session on that machine can call it. The launch command is what that machine
/// would start; a key, if the plugin needs one, never leaves the machine -
/// `has_key` only records that the machine has one.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct McpServerEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<McpConnection>,
    /// `catalogId@machine` from the marketplace; `custom-…@machine` when
    /// written by hand.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    pub name: String,
    pub detail: String,
    /// The launch command, as that machine would start it.
    pub command: String,
    pub machine: MachineId,
    pub needs_key: bool,
    #[serde(default)]
    pub has_key: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_true() -> bool {
    true
}

/// One plugin installed on this machine (the Plugins page). The six
/// harnesses are built-in plugins and are never stored here - only whether
/// the user turned one off.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct InstalledPlugin {
    /// The plugin's name: its marketplace entry's name, or for a direct
    /// install its manifest's. Unique within its marketplace only - the
    /// same name from two marketplaces installs side by side.
    pub name: String,
    /// The marketplace it came from; `local` for a folder, git repo or
    /// archive installed directly (what 6a's installs were, unnamed).
    #[serde(default = "local_marketplace")]
    pub marketplace: String,
    /// What exactly was fetched - the commit, the archive's sha256, the
    /// npm version, a folder's content hash - so an update can tell a
    /// changed plugin from the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    /// The command a `command` source printed the plugin folder with,
    /// exactly as the user approved it: only this command ever runs again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<ApprovedCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub runtime: PluginRuntime,
    /// The powers it declared, which the user approved at install.
    #[serde(default)]
    pub powers: Vec<PluginPower>,
    pub source: PluginSource,
    pub scope: PluginScope,
    /// The project a Project or Project-local install belongs to. Never
    /// set for a Machine or Global one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// What it adds to OpenRemote, as read and approved at install:
    /// harnesses, agent tools, composer inputs, views, its settings. Like
    /// `powers` and `scope`, this is the install record - nothing the plugin
    /// writes afterwards (its settings values, its files) changes it; only a
    /// new install the user approves does.
    #[serde(default)]
    pub contributes: PluginContributions,
    /// The harness this plugin provides, when it provides one. The record
    /// keeps the id and name for the plugin list; the daemon re-reads the
    /// folder's manifest when it probes the driver, so the folder stays the
    /// one source of truth for the driver path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<PluginHarnessRef>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub installed_at: i64,
    pub updated_at: i64,
}

/// The harness a plugin declares, as its install record remembers it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct PluginHarnessRef {
    pub id: String,
    pub name: String,
}

fn local_marketplace() -> String {
    LOCAL_MARKETPLACE.to_string()
}

/// The marketplace name a direct install (folder, git repo, archive) is
/// filed under. No real marketplace may take it.
pub const LOCAL_MARKETPLACE: &str = "local";

impl InstalledPlugin {
    /// `name@marketplace` - the plugin's id on the machine, in routes and
    /// in the store. An install for one project carries the project too
    /// (`name@marketplace~<project>`), so the same plugin can serve two
    /// projects side by side.
    pub fn id(&self) -> String {
        plugin_id(&self.name, &self.marketplace, self.scope, self.project)
    }
}

/// The account's word that a plugin is installed for every device (or was,
/// when `removed`). Devices trade these over Cloud and keep the latest
/// write. A record is news, never an approval: a device that lacks the
/// plugin lists it for the user, who reviews the copy and installs it as
/// any other plugin is installed. Its `powers` are what the device that
/// installed it approved, shown for that review and granted by nothing.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct GlobalPluginRecord {
    pub name: String,
    pub marketplace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub runtime: PluginRuntime,
    #[serde(default)]
    pub powers: Vec<PluginPower>,
    pub source: PluginSource,
    /// The installed folder's content hash: a copy fetched from another
    /// device is offered for review only when it is exactly these bytes.
    pub resolved: String,
    /// The sha256 of the folder's archive as every device packs it: a copy
    /// fetched from another device is checked against it before a byte of
    /// it is unpacked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<String>,
    /// When and where it last changed: the latest write wins.
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<crate::ids::DeviceId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

impl GlobalPluginRecord {
    /// The id the plugin has on every device (`name@marketplace`).
    pub fn id(&self) -> String {
        plugin_id(&self.name, &self.marketplace, PluginScope::Global, None)
    }

    /// Whether this is a later write than `other`. The same moment from two
    /// devices is settled by the device id, so every device keeps the same
    /// one.
    pub fn newer_than(&self, other: &GlobalPluginRecord) -> bool {
        let key = |r: &GlobalPluginRecord| (r.at, r.by.map(|d| d.to_string()));
        key(self) > key(other)
    }
}

/// A plugin's id from its parts (see `InstalledPlugin::id`). Only a Project
/// or Project-local install carries its project; for the other scopes the
/// project is ignored, so one plugin never has two ids on a machine.
pub fn plugin_id(
    name: &str,
    marketplace: &str,
    scope: PluginScope,
    project: Option<ProjectId>,
) -> String {
    match project {
        Some(project) if scope.is_project() => format!("{name}@{marketplace}~{project}"),
        _ => format!("{name}@{marketplace}"),
    }
}

/// What a plugin adds to OpenRemote - its openremote.json's `contributes`,
/// read and checked at install. Every list is always present on the wire,
/// and an install record saved before this existed reads as adding nothing.
#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
pub struct PluginContributions {
    /// The harness it drives, which pickers offer beside the built-in six.
    /// This is the summary the install review shows: the plugin's `harness`
    /// block (one per plugin) stays the one place the driver, models and
    /// permission words are declared, and the registry reads it from there.
    #[serde(default)]
    pub harnesses: Vec<PluginHarnessRef>,
    /// Tools a chat's agent can call (through OpenRemote's MCP server).
    #[serde(default)]
    pub tools: Vec<ToolContribution>,
    /// Buttons in a composer's bottom row.
    #[serde(default)]
    pub composer_inputs: Vec<ComposerInputContribution>,
    /// Pages of its own: a sidebar tile, a Machines section, a Settings page.
    #[serde(default)]
    pub views: Vec<ViewContribution>,
    /// The values the user sets for it (Settings > Plugins > its name).
    #[serde(default)]
    pub settings: Vec<SettingField>,
    /// The moments of a chat's turn its program is told of. Words, not an
    /// enum: a record a newer daemon wrote must still load on an older one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<String>,
}

impl PluginContributions {
    pub fn is_empty(&self) -> bool {
        self.harnesses.is_empty()
            && self.tools.is_empty()
            && self.composer_inputs.is_empty()
            && self.views.is_empty()
            && self.settings.is_empty()
    }
}

/// One tool a plugin gives a chat's agent. The agent sees it as
/// `<plugin>__<name>` on OpenRemote's MCP server.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ToolContribution {
    pub name: String,
    pub description: String,
    /// A JSON Schema object for the tool's arguments (MCP's own spelling,
    /// `inputSchema`, reads too).
    #[serde(default = "object_schema", alias = "inputSchema")]
    pub input_schema: serde_json::Value,
    /// The plugin says the tool only reads. Shown to the agent as MCP's
    /// read-only hint; it never skips the chat's own approval.
    #[serde(default)]
    pub read_only: bool,
    /// How long a call may take before the agent is told it timed out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
}

fn object_schema() -> serde_json::Value {
    serde_json::json!({"type": "object"})
}

/// A button a plugin adds to the composer's bottom row. Its `entry` is a
/// page the console runs in a sandboxed frame.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ComposerInputContribution {
    pub id: String,
    pub label: String,
    /// A Phosphor icon name, as the console draws its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// A page a plugin adds, run in a sandboxed frame from its own files.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct ViewContribution {
    pub id: String,
    pub title: String,
    /// Where it shows: `sidebar` (a tile under Plugins), `machines` (a
    /// section of the Machines view) or `settings` (its Settings page).
    pub place: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The page, a path inside the plugin's folder.
    pub entry: String,
}

/// One value the user sets for a plugin.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct SettingField {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// Hint shown inside an empty text or number input when no default is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// Never set for a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// The choices of an `enum`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SettingOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// The plugin can't run until this one is set.
    #[serde(default)]
    pub required: bool,
    /// A secret only: the key of the text setting that holds the one
    /// address this secret is ever sent to. A JavaScript plugin's request
    /// that names the secret in a header goes only to that address (or
    /// under it); with none, the secret goes wherever the plugin sends it.
    #[serde(
        default,
        rename = "sendTo",
        alias = "send_to",
        skip_serializing_if = "Option::is_none"
    )]
    pub send_to: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    String,
    /// Stored privately and never shown again - only whether it is set.
    Secret,
    Boolean,
    Number,
    Enum,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

/// A `command` source's command as the user approved it at install.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ApprovedCommand {
    pub command: String,
    pub timeout_secs: u64,
}

/// A plugin marketplace the user added, or one OpenRemote added for them
/// (Plugins > Marketplaces). Its catalog is Claude Code's own
/// `.claude-plugin/marketplace.json`, cached on disk; this record is what
/// the machine remembers about it.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct MarketplaceRecord {
    /// The catalog's own `name` - what plugin ids end in.
    pub name: String,
    pub source: MarketplaceSource,
    /// Off hides it from Discover; what was installed from it stays.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// OpenRemote's own marketplace can be turned off, not removed.
    #[serde(default = "default_true")]
    pub removable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub plugin_count: usize,
    pub added_at: i64,
    /// The last time its catalog was fetched; never, until the first
    /// Discover opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refreshed_at: Option<i64>,
    /// Why the last fetch failed, in its own words. The cached copy (if
    /// any) keeps serving Discover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// For installed plugins whose entry follows a branch with no version
    /// to compare: the commit that branch pointed at when the catalog was
    /// last fetched, by plugin name. Unequal to what was installed means
    /// an update.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub heads: BTreeMap<String, String>,
}

/// Where a marketplace's catalog is fetched from - the forms Claude Code's
/// own `marketplace add` takes.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MarketplaceSource {
    /// `owner/repo` on GitHub, cloned over https.
    Github {
        repo: String,
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    /// Any git repository by URL.
    Git {
        url: String,
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    /// A folder on this machine, read in place.
    Directory { path: String },
    /// A link to a `marketplace.json` alone: its entries must point
    /// elsewhere, there are no files beside it.
    Url { url: String },
}

/// How a plugin runs. `content` is a Claude Code plugin with no
/// OpenRemote part of its own: skills, agents, commands, hooks, MCP.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PluginRuntime {
    Process,
    Js,
    Wasm,
    Content,
}

/// What a plugin may do, declared in its manifest and approved by the
/// user at install.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PluginPower {
    /// Start programs on this machine.
    RunPrograms,
    /// Read chats and the project's files.
    ReadChats,
    /// Give agents tools; start, steer and stop chats.
    AgentTools,
    /// Reach the internet.
    Network,
    /// Use the microphone.
    Microphone,
    /// Turn speech into text with the user's voice models.
    SpeechToText,
    /// Read text aloud with the user's voice models.
    TextToSpeech,
}

/// Where an installed plugin came from - what an update fetches again.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginSource {
    Folder {
        path: String,
    },
    Git {
        url: String,
    },
    Archive {
        location: String,
    },
    /// An entry in a marketplace's catalog; `from` says, in a line, where
    /// the entry itself fetched it (a repo, a subfolder, a package).
    Marketplace {
        marketplace: String,
        plugin: String,
        from: String,
    },
}

/// Who a plugin is installed for.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PluginScope {
    /// Every device of the account: approved once, installed on each.
    Global,
    /// This machine only.
    Machine,
    /// One project on this machine, its files kept outside the repo.
    ProjectLocal,
    /// One project, its files in the repo (`.openremote/plugins/`), so
    /// whoever clones it finds it - and approves it before it runs.
    Project,
}

impl PluginScope {
    pub fn is_project(self) -> bool {
        matches!(self, PluginScope::ProjectLocal | PluginScope::Project)
    }
}

/// What makes a rule fire. The kinds with real event sources - the clock
/// and an arriving webhook. The connector-backed kinds (pipeline, errors,
/// review, release) appear when their connectors do.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    Schedule,
    Webhook,
}

/// One rule's trigger, in its own words.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Trigger {
    pub kind: TriggerKind,
    /// `HH:MM` local, for schedules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// A repeating cadence in minutes, for schedules. Exactly one of
    /// `time`, `every_minutes`, `once_at` and `cron` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_minutes: Option<u32>,
    /// A one-time schedule, as Unix milliseconds. Mutually exclusive with
    /// both repeating forms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub once_at: Option<i64>,
    /// A time on chosen days of the week, for schedules: `0 18 * * 1-5` is
    /// every weekday at 18:00, local. Mutually exclusive with the other forms,
    /// and a field of its own beside `time`: an RMA that does not know it finds
    /// no schedule and runs nothing, where it would have run a `time` every day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,
    /// The webhook's own key - every hook URL carries one; a request
    /// without the matching key does not fire the rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AutomationPriority {
    Essential,
    Recommended,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AutomationRunStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
    Unknown,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct AutomationRun {
    pub id: uuid::Uuid,
    pub status: AutomationRunStatus,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Why the run failed, when RMA knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// How long nothing may happen in an automation's run before it is stopped,
/// where the rule does not say.
pub const RUN_QUIET_MINUTES: u32 = 2 * 60;
/// What a rule may say. A run this old is stopped even while it works.
pub const RUN_LONGEST_MINUTES: u32 = 24 * 60;

/// One automation: when a trigger fires, a chat opens on the rule's
/// machine with the rule's task. Run-now is the same path by hand.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct AutomationRule {
    pub id: RuleId,
    pub name: String,
    pub trigger: Trigger,
    pub harness: String,
    /// The added account its chats run on; none for the App's existing sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The harness's own effort word the rule's chat opens with, carried
    /// the way a chat's effort is (claude `--effort`, codex
    /// `model_reasoning_effort`). Unset means the harness's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The harness's own permission word the rule's chat opens with
    /// (claude `--permission-mode`, codex `approvalPolicy`). Unset means
    /// the harness's own default holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// The chat's workspace - absolute, validated at save time.
    pub workspace: PathBuf,
    pub machine: MachineId,
    pub task: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<AutomationPriority>,
    #[serde(default)]
    pub pause_on_failures: bool,
    /// A run in which nothing happens for so long is stopped. None is
    /// [`RUN_QUIET_MINUTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_minutes: Option<u32>,
    #[serde(default)]
    pub consecutive_failures: u32,
    /// Newest first. Server-managed; editing a rule never rewrites its runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<AutomationRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_chat: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A registered project: the folders a chat's workspace can belong to.
/// Exactly one folder this release - the list is the multi-folder future,
/// arriving additively. A project never stores its name: it *is* its
/// folder's basename, so the disk stays the only place the name lives.
/// Removing a project unregisters it - the folder on disk, and every chat
/// that ran in it, are untouched.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Project {
    pub id: ProjectId,
    /// The folders that make up the project - one this release, absolute
    /// existing directories, no folder registered twice.
    pub folders: Vec<PathBuf>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl McpServerEntry {
    /// The console's state word, derived like the design rules: a
    /// disabled plugin is off; one still waiting on its key acknowledgment
    /// is `needs-key`; otherwise it rides sessions - running.
    pub fn state(&self) -> &'static str {
        if !self.enabled {
            "off"
        } else if self.needs_key && !self.has_key {
            "needs-key"
        } else {
            "running"
        }
    }

    /// The server id on a harness's own MCP wire.
    pub fn server_id(&self) -> String {
        self.catalog_id
            .clone()
            .unwrap_or_else(|| self.name.to_lowercase().replace([' ', '_'], "-"))
    }
}

/// One machine as the console sees it: the machine plus what is really on
/// it - the harness inventory (the daemon's own probe), the chats running
/// there, the agent's presence over the last 24 hours, and the harnesses
/// that could be installed.
#[derive(Clone, Serialize, Debug)]
pub struct MachineView {
    pub machine: Machine,
    pub harnesses: Vec<Harness>,
    pub sessions: Vec<Session>,
    /// 48 half-hour slices over the last 24h, oldest first; true = the
    /// agent was present (the daemon runs, or the check-in arrived).
    pub presence: Vec<bool>,
    pub installable: Vec<InstallSpec>,
}

/// Coarse turn outcome for grid-at-a-glance; the harness's own string rides
/// beside it verbatim in the `turn.completed` event.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Completed,
    Interrupted,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    User,
    Assistant,
}

/// A transcript message. Tool executions are their own events, not messages.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ChatMessage {
    pub id: String,
    pub turn: u64,
    pub role: MessageRole,
    pub text: String,
    /// Set on a user-role message another agent sent (a lead's brief, a
    /// worker's report): the chat shows who it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// The email of the teammate who wrote it, in a chat its owner handed to
    /// them. To the App it is the user's own message, so it is no `origin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The pictures the user sent with it (pasted, dropped, a page's
    /// screenshot), kept in the blob store of the device that runs the
    /// chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRef>,
    /// The local pictures, sound and video a reply names in its own words
    /// (`![chart](out/chart.png)`), kept when the reply settled. `source` is
    /// the address as the reply wrote it, so the reader finds its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaRef>,
}

/// Something kept to be seen, heard or read in the chat: a picture, a sound,
/// a video, a document. Named by hash like [`ImageRef`], with what a card
/// needs to draw itself before the bytes arrive.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct MediaRef {
    pub blob: String,
    pub mime: String,
    /// The file's own name, for the card and a saved copy.
    pub name: String,
    /// The size in bytes: a reader on another device fetches in parts and
    /// needs to know when it has them all.
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// The path or address it came from, as it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// What a tool call put in front of the user, as its own card in the chat.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shown {
    Media {
        #[serde(flatten)]
        media: MediaRef,
    },
    Link {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
    },
    Artifact {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u64>,
        title: String,
        /// `document`, `slides`, `page` and so on.
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
    },
    /// A kind a newer version writes: the event still reads, and the card is
    /// left out.
    #[serde(other)]
    Unknown,
}

/// A picture as an event names it: the sha256 its bytes are kept under in
/// the blob store, and its type. The bytes never ride the event log - a
/// screenshot outweighs a whole transcript, and every device copies the
/// log - so a device that wants to show one asks the device that runs the
/// chat.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ImageRef {
    pub blob: String,
    pub mime: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Approval,
    Question,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum DecisionState {
    Pending,
    Answered,
    /// The App closed the request, or the turn or session ended unanswered.
    Retired,
}

/// One answer choice the console renders, with the harness's own words.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct DecisionOption {
    pub id: String,
    pub label: String,
}

/// One concept, two kinds: approvals and questions both block the harness.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Decision {
    pub id: DecisionId,
    pub session_id: SessionId,
    pub turn: u64,
    pub kind: DecisionKind,
    pub state: DecisionState,
    /// The harness-native request, verbatim (e.g. claude `can_use_tool` params).
    pub harness_request: serde_json::Value,
    /// The harness's own correlation id for the request (claude control
    /// `request_id`) - what an answer is routed with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_ref: Option<String>,
    /// The tool the harness asked about, in its own vocabulary
    /// (`Bash`, `commandExecution`, opencode's action word, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Answer choices rendered with the harness's own vocabulary.
    pub options: Vec<DecisionOption>,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<DecisionAnswer>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct DecisionAnswer {
    pub choice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<QuestionReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_input: Option<serde_json::Value>,
    pub answered_at: i64,
}

/// A question's reply is separate from a permission choice or a new prompt.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QuestionReply {
    Answers { answers: Vec<Vec<String>> },
    Skip,
    Text { text: String },
}

impl Decision {
    pub fn blocks_turn(&self) -> bool {
        self.state == DecisionState::Pending
            && self.harness_request["openremote_nonblocking_question"] != true
    }

    /// Whether a subagent asked. It can go on working after the turn that
    /// started it, so its request stays open past that turn's end, until the
    /// App settles it or its process ends. The driver marks these.
    pub fn from_subagent(&self) -> bool {
        self.harness_request["openremote_from_subagent"] == true
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    /// Accepted and queued; the outcome isn't known yet (a crash in this
    /// window surfaces as `unknown` - uncertain work is never resent).
    Accepted,
    Completed,
    Failed,
}

/// Dedup record for one mutating request, keyed by the client's `request_id`.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Receipt {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    pub status: ReceiptStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub updated_at: i64,
}

/// A git tree snapshot captured around one turn of a local chat.
///
/// The tree objects live in the chat's local git repository under
/// `refs/openremote/snapshots/<chat>/<turn>`. Records remain local to the
/// machine whose working tree produced them and never replicate over Cloud.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct TurnSnapshot {
    pub session_id: SessionId,
    pub turn: u64,
    /// Top-level working tree directory of the git repository.
    pub repo_root: PathBuf,
    /// Git tree object SHA captured immediately before the turn started.
    pub pre_turn_tree_sha: String,
    /// Git ref keeping `pre_turn_tree_sha` reachable from garbage collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_turn_ref: Option<String>,
    /// Git tree object SHA captured once the turn settled, when recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_turn_tree_sha: Option<String>,
    /// Git ref keeping `post_turn_tree_sha` reachable from garbage collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_turn_ref: Option<String>,
    /// Unix timestamp in milliseconds when the pre-turn snapshot was captured.
    pub created_at: i64,
    /// Unix timestamp in milliseconds when the post-turn snapshot was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<i64>,
    /// First event sequence number of this turn in `events.jsonl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_start_seq: Option<u64>,
}

/// How deeply RMA layers its own tools, plugins, and cross-App controls over
/// a chat's coding App.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationLevel {
    /// Straight to the coding App: no RMA MCP tools, plugins, or in-chat App
    /// switching. Users still choose their App when starting a chat.
    Direct,
    /// Default RMA: cross-App agents, in-chat App switching, browser tools,
    /// MCP servers, and scoped plugins. "ultra" was a third level that added
    /// only a label: a saved one, or one an older console sends, means this.
    #[default]
    #[serde(alias = "ultra")]
    Standard,
}

impl IntegrationLevel {
    pub const fn is_direct(self) -> bool {
        matches!(self, Self::Direct)
    }

    pub const fn allows_integrations(self) -> bool {
        !self.is_direct()
    }

    pub const fn allows_app_switch(self) -> bool {
        !self.is_direct()
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Standard => "standard",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "direct" => Some(Self::Direct),
            "standard" | "ultra" => Some(Self::Standard),
            _ => None,
        }
    }
}

#[cfg(test)]
mod plugin_tests {
    use super::*;

    #[test]
    fn a_plugins_id_carries_its_project_only_for_a_project_scope() {
        let project = ProjectId::new();
        let id = |scope, project| plugin_id("shout", "local", scope, project);
        assert_eq!(id(PluginScope::Machine, None), "shout@local");
        assert_eq!(id(PluginScope::Global, None), "shout@local");
        assert_eq!(
            id(PluginScope::Project, Some(project)),
            format!("shout@local~{project}")
        );
        assert_eq!(
            id(PluginScope::ProjectLocal, Some(project)),
            format!("shout@local~{project}")
        );
        // A project on a machine or Global record is ignored, so one plugin
        // never has two ids there.
        assert_eq!(id(PluginScope::Machine, Some(project)), "shout@local");
        assert_eq!(id(PluginScope::Global, Some(project)), "shout@local");
    }

    #[test]
    fn scopes_read_and_write_their_snake_case_words() {
        for (scope, word) in [
            (PluginScope::Global, "global"),
            (PluginScope::Machine, "machine"),
            (PluginScope::ProjectLocal, "project_local"),
            (PluginScope::Project, "project"),
        ] {
            assert_eq!(serde_json::to_value(scope).unwrap(), word);
            assert_eq!(
                serde_json::from_value::<PluginScope>(word.into()).unwrap(),
                scope
            );
        }
        assert!(PluginScope::Project.is_project() && PluginScope::ProjectLocal.is_project());
        assert!(!PluginScope::Machine.is_project() && !PluginScope::Global.is_project());
    }

    #[test]
    fn contributions_read_with_every_list_optional_and_write_every_list() {
        let none: PluginContributions = serde_json::from_str("{}").unwrap();
        assert!(none.is_empty());
        let written = serde_json::to_value(&none).unwrap();
        for key in ["harnesses", "tools", "composer_inputs", "views", "settings"] {
            assert_eq!(written[key], serde_json::json!([]), "{key}");
        }
        let c: PluginContributions = serde_json::from_value(serde_json::json!({
            "tools": [{"name": "shout", "description": "d", "inputSchema": {"type": "object", "properties": {"line": {"type": "string"}}}}],
            "composer_inputs": [{"id": "dictate", "label": "Dictate"}],
            "views": [{"id": "home", "title": "Home", "place": "sidebar", "entry": "ui/index.html"}],
            "settings": [
                {"key": "region", "type": "enum", "label": "Region", "options": [{"value": "eu", "label": "Europe"}]},
                {"key": "token", "type": "secret", "label": "Token", "required": true},
            ],
        }))
        .unwrap();
        assert!(!c.is_empty());
        // MCP's own spelling of the schema reads, and a tool without one
        // takes an object.
        assert_eq!(
            c.tools[0].input_schema["properties"]["line"]["type"],
            "string"
        );
        assert!(!c.tools[0].read_only && c.tools[0].timeout_secs.is_none());
        let bare: ToolContribution =
            serde_json::from_value(serde_json::json!({"name": "n", "description": "d"})).unwrap();
        assert_eq!(bare.input_schema, serde_json::json!({"type": "object"}));
        assert_eq!(c.settings[0].kind, SettingKind::Enum);
        assert!(c.settings[1].required && c.settings[1].default.is_none());
        // What is read is what is written.
        let again: PluginContributions =
            serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert_eq!(again, c);
    }

    #[test]
    fn turn_snapshot_round_trips_and_defaults_optional_fields() {
        let session_id = SessionId::new();
        let minimal: TurnSnapshot = serde_json::from_value(serde_json::json!({
            "session_id": session_id,
            "turn": 2,
            "repo_root": "/tmp/repo",
            "pre_turn_tree_sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "created_at": 1_700_000_000_000_i64,
        }))
        .expect("minimal turn snapshot decodes");
        assert_eq!(minimal.post_turn_tree_sha, None);
        assert_eq!(minimal.pre_turn_ref, None);
        assert_eq!(minimal.post_turn_ref, None);
        assert_eq!(minimal.completed_at, None);
        assert_eq!(minimal.turn_start_seq, None);

        let full = TurnSnapshot {
            session_id,
            turn: 2,
            repo_root: PathBuf::from("/tmp/repo"),
            pre_turn_tree_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            pre_turn_ref: Some(format!("refs/openremote/snapshots/{session_id}/2-pre")),
            post_turn_tree_sha: Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into()),
            post_turn_ref: Some(format!("refs/openremote/snapshots/{session_id}/2-post")),
            created_at: 1_700_000_000_000,
            completed_at: Some(1_700_000_005_000),
            turn_start_seq: Some(4),
        };
        let encoded = serde_json::to_value(&full).unwrap();
        let decoded: TurnSnapshot = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, full);
    }

    #[test]
    fn canonical_permission_modes_and_normalizer_cover_all_five_modes() {
        let base = canonical_permission_modes(false);
        assert_eq!(
            base.iter()
                .map(|m| (m.word.as_str(), m.label.as_str(), m.description.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                ("manual", "Manual", Some("Always ask before making changes")),
                (
                    "accept_edits",
                    "Accept edits",
                    Some("Automatically accept all file edits")
                ),
                ("plan", "Plan", Some("Create a plan before making changes")),
                (
                    "bypass_permissions",
                    "Bypass permissions",
                    Some("Accepts all permissions")
                ),
            ]
        );
        let with_auto = canonical_permission_modes(true);
        assert_eq!(with_auto.len(), 5);
        assert_eq!(with_auto[3].word, "auto");
        assert_eq!(with_auto[3].label, "Auto");
        assert_eq!(
            with_auto[3].description.as_deref(),
            Some("Let AI review permissions per command")
        );

        assert_eq!(normalize_canonical_permission("default"), Some("manual"));
        assert_eq!(normalize_canonical_permission("untrusted"), Some("manual"));
        assert_eq!(
            normalize_canonical_permission("acceptEdits"),
            Some("accept_edits")
        );
        assert_eq!(
            normalize_canonical_permission("accept-edits"),
            Some("accept_edits")
        );
        assert_eq!(
            normalize_canonical_permission("on-request"),
            Some("accept_edits")
        );
        assert_eq!(normalize_canonical_permission("plan"), Some("plan"));
        assert_eq!(normalize_canonical_permission("auto"), Some("auto"));
        assert_eq!(normalize_canonical_permission("auto_review"), Some("auto"));
        assert_eq!(
            normalize_canonical_permission("bypassPermissions"),
            Some("bypass_permissions")
        );
        assert_eq!(
            normalize_canonical_permission("never"),
            Some("bypass_permissions")
        );
        assert_eq!(
            normalize_canonical_permission("dontAsk"),
            Some("bypass_permissions")
        );
        assert_eq!(normalize_canonical_permission("unknown_custom"), None);

        // Old wire shape without "d" still deserializes cleanly.
        let legacy: PermissionWord =
            serde_json::from_value(serde_json::json!({"w": "ask", "l": "Ask first"})).unwrap();
        assert_eq!(legacy, PermissionWord::new("ask", "Ask first"));
    }

    #[test]
    fn integration_level_defaults_to_standard_and_round_trips() {
        assert_eq!(IntegrationLevel::default(), IntegrationLevel::Standard);
        assert!(IntegrationLevel::Direct.is_direct());
        assert!(!IntegrationLevel::Direct.allows_integrations());
        assert!(!IntegrationLevel::Direct.allows_app_switch());
        assert!(IntegrationLevel::Standard.allows_integrations());
        assert!(IntegrationLevel::Standard.allows_app_switch());

        for (raw, expected) in [
            ("direct", IntegrationLevel::Direct),
            ("standard", IntegrationLevel::Standard),
            ("  STANDARD ", IntegrationLevel::Standard),
        ] {
            assert_eq!(IntegrationLevel::parse(raw), Some(expected));
            let json = serde_json::to_string(&expected).unwrap();
            assert_eq!(json, format!("\"{}\"", expected.as_str()));
            let decoded: IntegrationLevel = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, expected);
        }
        assert_eq!(IntegrationLevel::parse("unknown"), None);
    }

    #[test]
    fn the_retired_ultra_level_reads_as_standard_and_is_never_written() {
        let saved: IntegrationLevel = serde_json::from_str("\"ultra\"").unwrap();
        assert_eq!(saved, IntegrationLevel::Standard);
        assert_eq!(serde_json::to_string(&saved).unwrap(), "\"standard\"");
        assert_eq!(
            IntegrationLevel::parse("  ULTRA "),
            Some(IntegrationLevel::Standard)
        );
    }
}
