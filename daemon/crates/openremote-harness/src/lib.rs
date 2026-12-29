//! The harness-neutral driver vocabulary. Every harness crate (claude,
//! codex, grok, pi, opencode, agy, …) builds its driver on these types so
//! the supervisor stays harness-agnostic: it spawns through a registry,
//! consumes `DriverEvent`s, and routes answers back with the harness's own
//! correlation id.

pub mod anthropic_wire;
pub mod connection;
pub mod context;
pub mod events;
pub mod line_reader;
pub mod linux_guard;
pub mod paths;
pub mod process;
pub mod question;
pub mod startup;
#[cfg(windows)]
mod store_package;
pub mod tasks;
pub mod titles;

pub use events::{ApprovalRequest, DecisionSpec, DriverEvent, offer_stderr, without_ansi};
pub use line_reader::LineReader;
pub use process::kill_tree;
#[cfg(windows)]
pub use store_package::store_package_dirs;

use std::path::PathBuf;

/// A failure inside any driver, in vocabulary the supervisor can route.
#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error("spawn failed: {0}")]
    Spawn(String),
    #[error("harness process io: {0}")]
    Io(#[from] std::io::Error),
    /// The App ended, or never got ready, before a chat could use it. Whole
    /// sentences, shown as they are: how it ended, then its own last words on
    /// the lines after.
    #[error("{0}")]
    Start(String),
    #[error("harness protocol: {0}")]
    Protocol(String),
    #[error("harness rejected the call: {0}")]
    Harness(String),
    /// The App does not know what the call was about, or no longer does.
    #[error("harness rejected the call: {0}")]
    NotFound(String),
    #[error("harness process is gone")]
    Gone,
    /// The chat is limited to its folder and the App can't hold it there.
    /// Whole sentences, shown as they are.
    #[error("{0}")]
    Limited(String),
}

/// A picture as a harness's wire carries it: its type and its bytes in
/// base64. `path` is the same picture as a file, for a harness that reads
/// pictures from disk (codex's local images); the others ignore it, and a
/// picture from a tool result has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub mime: String,
    pub data: String,
    pub path: Option<PathBuf>,
}

/// One message for a harness: the text it reads and the pictures that
/// ride with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    pub images: Vec<Image>,
}

impl Prompt {
    /// A message of words alone.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            images: Vec::new(),
        }
    }

    /// The words, for a harness that reads no pictures. A message that
    /// carries some is refused in so many words - never sent without them,
    /// which would leave the agent answering about pictures it never saw.
    pub fn text_only(&self, harness: &str) -> Result<&str, DriverError> {
        if self.images.is_empty() {
            Ok(&self.text)
        } else {
            Err(DriverError::Harness(format!(
                "{harness} doesn't read pictures - send the message without them"
            )))
        }
    }
}

/// How a harness's CLI was found. `NodeScript` covers the npm layout where
/// the CLI is a script driven by node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    Executable(PathBuf),
    NodeScript { node: PathBuf, script: PathBuf },
    Unavailable,
}

impl Resolution {
    pub fn is_available(&self) -> bool {
        !matches!(self, Resolution::Unavailable)
    }
}

/// The Windows creation flags every harness child spawn carries. The
/// daemon runs console-less in both production modes (a Tauri sidecar; a
/// service), so Windows would otherwise allocate a fresh visible console
/// for every console-subsystem child: a window per session for the
/// persistent harnesses, a flash per prompt for the process-per-prompt
/// ones. CREATE_NO_WINDOW suppresses that - the same flag the installer's
/// `detach()` already sets in openremote-daemon/src/install.rs.
/// CREATE_NEW_PROCESS_GROUP puts each child in its own group so a Ctrl-C
/// typed into a shared console (the daemon run by hand, a test run)
/// cannot kill a harness the supervisor did not order to die.
#[cfg(windows)]
pub fn creation_flags() -> u32 {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
}

/// What a harness CLI calls its own version: `<program> <leading> --version`,
/// first non-empty line, trimmed, capped. `None` when the CLI did not answer
/// in time or could not be started at all.
///
/// This exists so an answer to one of our own handshakes that we do not
/// recognise can be reported as "claude 2.1.0 answered a shape this build
/// does not speak" instead of "this harness ships no models". Those are two
/// different problems with two different fixes, and only the version tells
/// them apart. `--version` prints and exits: no model runs and no account is
/// reached. A version is worth putting in a failure sentence, never worth
/// failing over, which is why the answer is an `Option` and not a `Result`.
pub async fn cli_version(
    program: &std::path::Path,
    leading: &[std::ffi::OsString],
) -> Option<String> {
    const DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);
    const CAP: usize = 120;
    let mut command = paths::app_command(program);
    command
        .args(leading)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        // A CLI that hangs on the flag must not outlive this probe.
        .kill_on_drop(true);
    // Windows: no console flash, no Ctrl-C from a shared console; the why
    // lives on creation_flags above.
    #[cfg(windows)]
    command.creation_flags(creation_flags());
    let output = tokio::time::timeout(DEADLINE, command.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let capped: String = line.chars().take(CAP).collect();
    Some(capped.trim_end().to_string())
}

/// A resolved model connection for one spawn: metadata plus the secret.
/// The secret's own Debug stays redacted, so spawn options never log it.
/// When RMA translates or holds the credential itself, the address and the
/// secret are the local gateway's and good for this process only.
#[derive(Clone, Debug)]
pub struct EndpointBinding {
    pub endpoint_id: String,
    pub harness: String,
    pub endpoint_name: String,
    pub base_url: String,
    pub auth_kind: openremote_core::EndpointAuthKind,
    pub secret: Option<openremote_core::EndpointSecret>,
    /// The format to speak at `base_url`.
    pub wire: openremote_core::connections::WireFormat,
    /// The model to run, with what is known about it. None leaves the App's
    /// own model names in place.
    pub model: Option<openremote_core::connections::ConnectionModel>,
}

/// Spawn options for one session's harness, harness-agnostic. Each driver
/// maps these onto its own flags.
#[derive(Clone, Debug, Default)]
pub struct SpawnOptions {
    pub cwd: PathBuf,
    pub model: Option<String>,
    /// A custom endpoint binding when the chat runs through one. None
    /// means the harness's own provider. Drivers that cannot honor a
    /// binding must refuse before spawning.
    pub endpoint: Option<EndpointBinding>,
    /// The harness's own permission/approval policy word, passed verbatim
    /// (terminology parity: claude `--permission-mode`, codex
    /// `approvalPolicy`, grok `--permission-mode`, agy `--mode`, opencode
    /// its own permission config through `OPENCODE_PERMISSION`, …).
    pub permission_mode: Option<String>,
    /// The chat's effort in the harness's own word, set at every start -
    /// the first spawn and each resume (claude `--effort`, codex
    /// `model_reasoning_effort`, pi `set_thinking_level`). A harness with
    /// no effort of its own ignores it.
    pub effort: Option<String>,
    /// Resume the harness's own conversation (claude `--resume=<id>`,
    /// codex `thread/resume`, pi `--session`, …).
    pub resume: Option<String>,
    /// Resume a copy of that conversation under an id of its own, and leave
    /// the original as it is (claude `--fork-session`, codex `thread/fork`).
    /// Harnesses without one ignore it: only those two are asked.
    pub fork: bool,
    pub include_deltas: bool,
    /// Run the harness's own fast mode (claude `fastMode`, codex service
    /// tier `fast`) - the harness's speed tier, never a model switch.
    pub fast: bool,
    /// MCP servers an enabled plugin asked to ride along - each harness
    /// maps these onto its own wire (claude `--mcp-config`, codex
    /// `mcp_servers.<id>.*` config overrides). A harness with no wire for
    /// them simply doesn't run plugins.
    pub mcp_servers: Vec<McpServer>,
    /// The folders of the plugins the user installed and left on - Claude
    /// Code's own plugin layout. claude loads each with `--plugin-dir`;
    /// the other harnesses get them when plugins reach every harness.
    pub plugin_dirs: Vec<PathBuf>,
    /// Tools that run without asking, in the harness's own names
    /// (OpenRemote's browser tools that only read: claude
    /// `--allowedTools`). A harness that asks for nothing ignores it.
    pub allowed_tools: Vec<String>,
    /// A folder in OpenRemote's own data, private to this user, where the
    /// harness keeps state it would otherwise write into the workspace (pi's
    /// transcripts). Each harness gets its own. None keeps a driver's older
    /// place, which is how a caller with no data folder still runs.
    pub state_dir: Option<PathBuf>,
    /// The added account the chat runs on. None keeps the App's existing
    /// sign-in. A driver that cannot apply one refuses before spawning.
    pub account: Option<AccountLaunch>,
    /// Sign in with ChatGPT access token for a direct Codex Responses
    /// provider. Requires an account, whose home keeps the thread state.
    pub codex_plan_token: Option<openremote_core::EndpointSecret>,
    /// Additional environment variables injected into the harness process
    /// (e.g. `RMA_CHAT_ID`, `RMA_DATA_DIR`, `RMA_TEAM_DEPTH`), applied before
    /// driver-owned overrides and never carrying bearer tokens.
    pub extra_env: Vec<(String, String)>,
    /// What the harness runs before and after each of the chat's tool calls,
    /// wired per process so the user's own hooks and settings are untouched.
    /// None when no plugin asks; a harness with no such wire ignores it.
    pub tool_hook: Option<ToolHook>,
    /// Commands and file edits may change files only in `cwd`, whatever the
    /// permission mode says. An App that can't enforce it never starts: only
    /// the backends that can are handed one.
    pub folder_limit: Option<FolderLimit>,
    /// Ask the App to guess the user's next message after each turn (claude
    /// `--prompt-suggestions`). The guess costs the user a small model call,
    /// so it is asked for only where somebody can use it. An App without one
    /// ignores it.
    pub prompt_suggestions: bool,
}

/// What a chat limited to its folder may still write, and may not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderLimit {
    /// A temporary folder of the chat's own, outside `cwd`.
    pub tmp: PathBuf,
    /// Files no command may read: what would let one ask RMA to act for it.
    pub unreadable: Vec<PathBuf>,
}

impl SpawnOptions {
    /// The home of the added account the chat runs on.
    pub fn account_home(&self) -> Option<&std::path::Path> {
        self.account.as_ref().map(|account| account.home.as_path())
    }

    /// For a driver that has no wire for added accounts: the chat stops here
    /// instead of running on the App's existing sign-in.
    pub fn refuse_account(&self) -> Result<(), DriverError> {
        if self.account.is_some() {
            return Err(DriverError::Harness(
                "This App can't use added accounts yet.".into(),
            ));
        }
        Ok(())
    }
}

/// How an App is started on one added account and on nothing else.
#[derive(Clone, Debug, Default)]
pub struct AccountLaunch {
    /// The account's own folder.
    pub home: PathBuf,
    /// Arguments that go before the App's own. The driver places them:
    /// [`Self::apply`] only sees a command whose arguments may be there.
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The variable a key travels in, and the key.
    pub secret: Option<(String, openremote_core::EndpointSecret)>,
    /// Variables that would point the App at another credential or provider.
    pub remove_env: Vec<String>,
}

impl AccountLaunch {
    /// Call last, after `extra_env` and anything the driver sets: removes,
    /// then sets.
    pub fn apply(&self, command: &mut tokio::process::Command) {
        for name in &self.remove_env {
            command.env_remove(name);
        }
        command.envs(self.env.iter().map(|(name, value)| (name, value)));
        if let Some((name, value)) = &self.secret {
            command.env(name, value.expose_secret());
        }
    }
}

/// A program a harness hands its own hook JSON on stdin, and whose answer it
/// reads from stdout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolHook {
    pub command: String,
    pub args: Vec<String>,
}

impl ToolHook {
    /// The longest a harness waits for it, in seconds.
    pub const TIMEOUT_SECS: u32 = 10;

    /// The command line, when it needs no quoting: the same in every shell.
    pub fn plain_line(&self) -> Option<String> {
        let plain = |word: &str| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "/:._-".contains(c))
        };
        let words: Vec<String> = self.words().collect();
        words.iter().all(|w| plain(w)).then(|| words.join(" "))
    }

    /// The command line for the system's own shell: PowerShell on Windows,
    /// where a quoted program needs the call operator, and `sh` elsewhere.
    pub fn shell_line(&self) -> String {
        self.plain_line().unwrap_or_else(|| {
            let (call, quoted): (_, fn(&str) -> String) = if cfg!(windows) {
                ("& ", powershell_quoted)
            } else {
                ("", |w| w.replace('\'', r"'\''"))
            };
            let words: Vec<String> = self.words().map(|w| format!("'{}'", quoted(&w))).collect();
            format!("{call}{}", words.join(" "))
        })
    }

    /// The program and its arguments. Forward slashes on Windows: a POSIX
    /// shell there takes a backslash for an escape.
    fn words(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(&self.command).chain(&self.args).map(|w| {
            if cfg!(windows) {
                w.replace('\\', "/")
            } else {
                w.clone()
            }
        })
    }
}

/// A word for inside PowerShell's single quotes. It takes the curly ones for
/// quotes as well, and any of them twice for one.
fn powershell_quoted(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}'..='\u{201B}') {
            out.push(c);
        }
    }
    out
}

/// One MCP server a session should start, from an enabled plugin on the
/// machine the session runs on.
#[derive(Clone, Debug)]
pub struct McpServer {
    /// The server's id on the harness's own wire (claude's key inside
    /// `mcpServers`, codex's `<id>` in `mcp_servers.<id>`).
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
}

/// What one decision answer means for the turn and the session - filled
/// from each harness's own semantics at the dispatch layer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnswerOutcome {
    /// The answer interrupts the running turn; its boundary event settles it.
    pub interrupts_turn: bool,
    /// The harness's own session-scope choice word was picked, granting
    /// this tool for the rest of the session (codex `acceptForSession`,
    /// opencode `always`) - named in the harness's own tool vocabulary.
    pub session_grant: Option<String>,
}

/// A change to a chat's settings. `None` means "leave it".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionSettings {
    pub model: Option<String>,
    /// The harness's own effort word (`low`, `high`, `max`, …).
    pub effort: Option<String>,
    /// The harness's own fast mode. `Some(false)` returns to its standard
    /// speed tier.
    pub fast: Option<bool>,
    /// The harness's own permission/approval word (claude
    /// `--permission-mode`, codex `approvalPolicy`). The supervisor saves
    /// it for the next turn; the running process keeps its launch word.
    pub permission_mode: Option<String>,
}

/// A model a harness advertises, in the harness's own words. Backs the
/// console's model slot; empty means the slot stays reserved. A plugin's
/// manifest declares a static catalog in the same shape, so the daemon
/// deserializes it as well as serializing it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ModelDescriptor {
    /// The pick word the harness's own picker takes (`opus`) or the full
    /// id when the harness offers no alias (`claude-fable-5-1[1m]`).
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The model id the harness actually runs once the pick word is
    /// resolved (`claude-opus-5-5`) - the value a running session
    /// reports back, where the harness splits pick word from id. The
    /// console matches both spellings against a session's model so a
    /// resolved id still finds its row's display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_model: Option<String>,
    /// The harness's own reasoning-effort words for this model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_efforts: Vec<String>,
    /// The harness's own marker for the entry a fresh chat runs (codex's
    /// `isDefault`, claude's `default` alias) - the pre-send fact where
    /// its config says nothing.
    #[serde(default)]
    pub is_default: bool,
    /// A short second line for the row, in the harness's own words: a cost
    /// tier with its flags (`3x · Recommended`), or the tagline the picker
    /// prints under a name. Optional, so a harness that fills neither field
    /// keeps a one line row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The notice the harness prints under a model (`May use data for AI
    /// training`), shown as the row's hover title rather than as its second
    /// line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A command a harness runs when a prompt starts with `/name`, in its own
/// words: a built-in, one of its skills, a plugin's (`plugin:skill`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CommandDescriptor {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What it takes after its name, as the harness hints it (`<issue>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub argument_hint: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

/// One of a harness's subagents, which a prompt can mention.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AgentDescriptor {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_has_the_last_word_on_the_environment_and_hides_its_key() {
        let launch = AccountLaunch {
            home: PathBuf::from("/accounts/one"),
            env: vec![("APP_HOME".into(), "/accounts/one".into())],
            secret: Some((
                "APP_KEY".into(),
                openremote_core::EndpointSecret::new("made-up-key".into()),
            )),
            remove_env: vec!["OTHER_KEY".into(), "APP_KEY".into()],
            ..Default::default()
        };
        let mut command = tokio::process::Command::new("app");
        // What `extra_env` or a driver put there first.
        command.env("OTHER_KEY", "ambient").env("APP_HOME", "/home");
        launch.apply(&mut command);
        let set: std::collections::HashMap<_, _> = command
            .as_std()
            .get_envs()
            .map(|(name, value)| (name.to_str().unwrap(), value.and_then(|v| v.to_str())))
            .collect();
        assert_eq!(set["OTHER_KEY"], None);
        assert_eq!(set["APP_HOME"], Some("/accounts/one"));
        assert_eq!(set["APP_KEY"], Some("made-up-key"));

        let opts = SpawnOptions {
            account: Some(launch),
            ..Default::default()
        };
        assert!(!format!("{opts:?}").contains("made-up-key"));
        let refusal = opts.refuse_account().unwrap_err().to_string();
        assert!(refusal.contains("This App can't use added accounts yet."));
        assert!(SpawnOptions::default().refuse_account().is_ok());
    }

    #[test]
    fn powershell_reads_a_quoted_word_back_as_it_was() {
        assert_eq!(powershell_quoted("C:/plain dir"), "C:/plain dir");
        assert_eq!(powershell_quoted("a'b\u{2019}c"), "a''b\u{2019}\u{2019}c");
    }

    #[test]
    fn a_descriptor_with_a_detail_and_a_note_round_trips_and_the_old_shape_still_parses() {
        // The new shape: a cost line and a data-use notice, neither required.
        let json = r#"{"model":"DeepSeek V4.1 Flash 10/17 • high","display_name":"DeepSeek V4.1 Flash 10/17 • high","detail":"3x · Recommended","note":"May use data for AI training","is_default":true}"#;
        let descriptor: ModelDescriptor = serde_json::from_str(json).expect("the new shape");
        assert_eq!(descriptor.detail.as_deref(), Some("3x · Recommended"));
        assert_eq!(
            descriptor.note.as_deref(),
            Some("May use data for AI training")
        );
        assert!(descriptor.is_default);
        let encoded = serde_json::to_value(&descriptor).expect("serialize");
        assert_eq!(encoded["detail"], "3x · Recommended");
        assert_eq!(encoded["note"], "May use data for AI training");

        // The old shape, written before the two fields existed, still reads.
        let old = r#"{"model":"opus","display_name":"Opus"}"#;
        let descriptor: ModelDescriptor = serde_json::from_str(old).expect("the old shape");
        assert_eq!(descriptor.detail, None);
        assert_eq!(descriptor.note, None);
        // And a descriptor with neither never serializes them.
        let encoded = serde_json::to_value(&descriptor).expect("serialize");
        assert!(encoded.get("detail").is_none());
        assert!(encoded.get("note").is_none());
    }

    #[tokio::test]
    async fn a_version_probe_reads_the_first_line_of_both_answers() {
        // `cargo` is the one program guaranteed to exist in the process
        // doing the asking, and `cargo --version` is a print-and-exit:
        // the probe must read it, not hang on it.
        let version = cli_version(std::path::Path::new(env!("CARGO")), &[]).await;
        let version = version.expect("cargo answers --version");
        assert!(
            version.starts_with("cargo "),
            "unexpected version line: {version}"
        );
        // A program that cannot be started is no version, never a panic.
        let missing = cli_version(std::path::Path::new("no-such-harness-cli-xyz"), &[]).await;
        assert_eq!(missing, None);
    }
}

/// What a harness offers a composer: its commands and its agents.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CommandCatalog {
    pub commands: Vec<CommandDescriptor>,
    pub agents: Vec<AgentDescriptor>,
}

/// What one of an App's own commands did when OpenRemote ran it through
/// the App's protocol rather than sending it as words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandRun {
    /// The App runs it as a turn and reports that turn's end itself.
    Turn,
    /// It finished when the call answered; the words are what the chat
    /// shows about it, if anything.
    Done(Option<String>),
}
