//! The harness registry: what's installed and how to drive it. Probing is
//! data-driven per harness crate; e2e injects fixture binaries through the
//! overrides map so every test drives the real spawn path.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use openremote_core::Harness;
use openremote_core::model::{AccountCheck, HarnessAccounts, PermissionWord};
use openremote_harness::{
    DriverError, DriverEvent, ModelDescriptor, Prompt, Resolution, SessionSettings, SpawnOptions,
};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::app_accounts::apps::{self, AccountApp};
use crate::app_checks::{self, Checks, Found, NODE};
use crate::plugin_driver::PluginDriver;
use crate::plugins::HarnessSpec;

// The harness-neutral answer semantics live with the driver vocabulary;
// the per-harness filling happens in `SessionDriver::answer` below.
pub use openremote_harness::AnswerOutcome;

/// One harness's driving backend: the resolved CLI plus the spawn it fronts.
#[derive(Clone)]
pub enum Backend {
    Claude(openremote_claude::Resolution),
    Codex(openremote_codex::Resolution),
    Grok(openremote_grok::Resolution),
    Pi(openremote_pi::Resolution),
    Opencode(openremote_opencode::Resolution),
    Agy(openremote_agy::Resolution),
    Muse(openremote_muse::Resolution),
    Freehand(crate::freehand::FreehandTarget),
    /// A harness an installed plugin provides. Its spec names the driver to
    /// spawn; the plugin owns everything the driver does.
    Plugin(Box<PluginBackend>),
    /// An Agent Client Protocol (ACP) CLI, built-in or configured by the user.
    Acp(Box<AcpBackend>),
}

/// The plugin side of a backend: the harness spec, as the plugin declared it.
#[derive(Clone)]
pub struct PluginBackend {
    pub spec: HarnessSpec,
}

/// The ACP side of a backend: declarative config plus its resolved CLI path.
#[derive(Clone)]
pub struct AcpBackend {
    pub config: openremote_acp::AcpHarnessConfig,
    pub resolution: Resolution,
}

/// A live session's driver, dispatch-only - every method reaches the
/// concrete driver behind the same vocabulary.
pub enum SessionDriver {
    Claude(openremote_claude::Driver),
    Codex(openremote_codex::Driver),
    Grok(openremote_grok::Driver),
    Pi(openremote_pi::Driver),
    Opencode(openremote_opencode::Driver),
    Agy(openremote_agy::Driver),
    Muse(openremote_muse::Driver),
    Freehand(openremote_acp::Driver),
    Plugin(PluginDriver),
    Acp(openremote_acp::Driver),
}

impl SessionDriver {
    /// Whether the chat's MCP servers ride this harness (claude's
    /// `--mcp-config`, codex's config overrides) - OpenRemote's own tools,
    /// the browser's among them, with them.
    pub fn rides_mcp(&self) -> bool {
        match self {
            SessionDriver::Claude(_)
            | SessionDriver::Codex(_)
            | SessionDriver::Opencode(_)
            | SessionDriver::Muse(_)
            | SessionDriver::Freehand(_)
            | SessionDriver::Acp(_) => true,
            // Pi says so itself at start: an older one has no MCP.
            SessionDriver::Pi(driver) => driver.rides_mcp(),
            // Grok has them only in chats that run from RMA's agent file.
            SessionDriver::Grok(driver) => driver.rides_mcp(),
            // A plugin driver says so in its manifest (`"mcp": true`).
            SessionDriver::Plugin(driver) => driver.rides_mcp(),
            _ => false,
        }
    }

    /// One message with its pictures. A harness that reads no pictures
    /// refuses a message that carries some (each driver says so in its
    /// own name).
    pub async fn send_prompt(&mut self, prompt: &Prompt) -> Result<(), DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Codex(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Grok(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Pi(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Opencode(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Agy(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Muse(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Freehand(driver) => driver.send_prompt(prompt).await,
            // A plugin's prompt carries pictures only when its manifest
            // says the driver reads them; the driver refuses them otherwise.
            SessionDriver::Plugin(driver) => driver.send_prompt(prompt).await,
            SessionDriver::Acp(driver) => driver.send_prompt(prompt).await,
        }
    }

    /// Whether this harness reads its pictures from files rather than
    /// from the message's own bytes (codex's `localImage` items).
    pub fn reads_image_files(&self) -> bool {
        matches!(self, SessionDriver::Codex(_))
    }

    /// Apply a live model, effort, or fast change in the harness's own
    /// words. A harness with no wire for a field says so - the console
    /// does not render that control.
    pub async fn apply_settings(&mut self, settings: &SessionSettings) -> Result<(), DriverError> {
        match self {
            // Claude's own slash commands (`/model`, `/effort`, `/fast`)
            // ride the user-message wire; the fresh init frame confirms.
            SessionDriver::Claude(driver) => driver.apply_settings(settings).await,
            // Codex's own wire is thread/settings/update - a turn/start
            // override is ignored once the thread adopted a model.
            SessionDriver::Codex(driver) => driver.apply_settings(settings).await,
            // OpenCode v2 switches the live session's model. v1, and
            // effort or fast, still answer with the start-time error so
            // the supervisor can restart the process onto the stored word.
            SessionDriver::Opencode(driver) => driver.apply_settings(settings).await,
            // Grok and Antigravity take model and effort on the process
            // that starts the chat. A running process has no wire for a
            // change; the supervisor restarts it onto the stored word.
            SessionDriver::Grok(_) | SessionDriver::Agy(_) | SessionDriver::Freehand(_) => Err(DriverError::Harness(
                "this harness applies model and effort when the chat starts - stop it and resume to change them".into(),
            )),
            SessionDriver::Pi(driver) => driver.apply_settings(settings).await,
            SessionDriver::Muse(driver) => driver.apply_settings(settings).await,
            // The seam has no live-settings wire in v1: a plugin applies its
            // stored facts when the chat starts, and the supervisor restarts
            // a stopped chat onto a changed word.
            SessionDriver::Plugin(driver) => driver.apply_settings(settings).await,
            SessionDriver::Acp(driver) => driver.apply_settings(settings).await,
        }
    }

    /// One of the App's own commands through its protocol (slash.rs routes
    /// `driver`). An App with no such call says so; the tables only route
    /// a command here for an App whose driver answers it.
    pub async fn run_command(
        &mut self,
        action: &str,
        args: &str,
    ) -> Result<openremote_harness::CommandRun, DriverError> {
        match self {
            SessionDriver::Codex(driver) => driver.run_command(action, args).await,
            SessionDriver::Opencode(driver) => driver.run_command(action, args).await,
            SessionDriver::Pi(driver) => driver.run_command(action, args).await,
            SessionDriver::Muse(driver) => driver.run_command(action, args).await,
            _ => Err(DriverError::Harness(format!(
                "this App has no call for /{action} here"
            ))),
        }
    }

    /// Ask the App what fills its context. `None` for an App that does not
    /// report it.
    pub async fn ask_context(
        &mut self,
    ) -> Result<
        Option<tokio::sync::oneshot::Receiver<openremote_harness::context::ContextUsage>>,
        DriverError,
    > {
        match self {
            SessionDriver::Claude(driver) => driver.ask_context().await.map(Some),
            _ => Ok(None),
        }
    }

    /// Ask the App for the chat's title. `again` asks for a new one, for a chat
    /// that has one or that says more by now. `None` for an App that writes
    /// none on request, or names its chats without being asked.
    pub async fn ask_title(
        &mut self,
        about: &str,
        again: bool,
    ) -> Result<Option<openremote_harness::titles::TitleAnswer>, DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.ask_title(about, again).await.map(Some),
            SessionDriver::Codex(driver) => Ok(Some(driver.ask_title(about))),
            SessionDriver::Pi(driver) => Ok(Some(driver.ask_title(about))),
            SessionDriver::Opencode(driver) if again => Ok(driver.ask_title()),
            _ => Ok(None),
        }
    }

    /// Tell the App the title it wrote, so its own list shows the same one.
    /// Claude Code keeps its first by itself.
    pub async fn keep_title(&mut self, title: &str, again: bool) {
        match self {
            SessionDriver::Claude(driver) if again => {
                let _ = driver.keep_title(title).await;
            }
            SessionDriver::Codex(driver) => driver.keep_title(title).await,
            SessionDriver::Opencode(driver) => driver.keep_title(title),
            _ => {}
        }
    }

    /// Ask for the end of what a running task wrote. `None` for an App that
    /// sends that by itself, or not at all.
    pub async fn ask_task_output(
        &mut self,
        task: &str,
    ) -> Option<openremote_harness::tasks::TaskAnswer> {
        match self {
            SessionDriver::Claude(driver) => driver.ask_task_output(task).await.ok(),
            SessionDriver::Codex(driver) => driver.task_output(task),
            SessionDriver::Opencode(driver) => driver.ask_task_output(task),
            SessionDriver::Muse(driver) => driver.task_output(task),
            _ => None,
        }
    }

    /// End one running task. An App that answers later leaves its answer to
    /// wait for.
    pub async fn stop_task(
        &mut self,
        task: &str,
    ) -> Result<Option<openremote_harness::tasks::TaskAnswer>, DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.stop_task(task).await.map(Some),
            SessionDriver::Codex(driver) => driver.stop_task(task).await.map(|()| None),
            SessionDriver::Opencode(driver) => driver.stop_task(task).await.map(|()| None),
            SessionDriver::Muse(driver) => driver.stop_task(task).await.map(|()| None),
            _ => Err(DriverError::Harness(
                "this App has no call that stops one task".into(),
            )),
        }
    }

    /// Set the size the App summarizes at on its own, or let it pick.
    pub async fn set_auto_compact(&mut self, size: Option<u64>) -> Result<(), DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.set_auto_compact(size).await,
            _ => Err(DriverError::Harness(
                "this App has no setting for when it summarizes".into(),
            )),
        }
    }

    /// Stop or go on guessing the user's next message in the running process.
    /// An App that takes no such word follows the choice at its next start.
    pub async fn set_prompt_suggestions(&mut self, on: bool) -> Result<(), DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.set_prompt_suggestions(on).await,
            _ => Ok(()),
        }
    }

    pub async fn interrupt(&mut self) -> Result<(), DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.interrupt().await,
            SessionDriver::Codex(driver) => driver.interrupt().await,
            SessionDriver::Grok(driver) => driver.interrupt().await,
            SessionDriver::Pi(driver) => driver.interrupt().await,
            SessionDriver::Opencode(driver) => driver.interrupt().await,
            SessionDriver::Agy(driver) => driver.interrupt().await,
            SessionDriver::Muse(driver) => driver.interrupt().await,
            SessionDriver::Freehand(driver) => driver.interrupt().await,
            SessionDriver::Plugin(driver) => driver.interrupt().await,
            SessionDriver::Acp(driver) => driver.interrupt().await,
        }
    }

    pub async fn answer(
        &mut self,
        harness_ref: &str,
        choice: &str,
        request: &Value,
        tool_name: Option<&str>,
    ) -> Result<AnswerOutcome, DriverError> {
        match self {
            SessionDriver::Claude(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                // A chat-wide yes is noted as the rules Claude Code was given.
                Ok(openremote_claude::answer_outcome(choice, request))
            }
            SessionDriver::Codex(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                // Codex's own semantics (schema): decline continues the
                // turn, cancel interrupts it, acceptForSession grants the
                // tool for the session.
                Ok(AnswerOutcome {
                    interrupts_turn: choice == "cancel",
                    session_grant: (choice == "acceptForSession")
                        .then(|| tool_name.unwrap_or("tool").to_string()),
                })
            }
            SessionDriver::Grok(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                Ok(AnswerOutcome::default())
            }
            SessionDriver::Pi(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                Ok(AnswerOutcome::default())
            }
            SessionDriver::Opencode(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                // OpenCode's own words: `always` grants the action for the
                // session.
                Ok(AnswerOutcome {
                    interrupts_turn: false,
                    session_grant: (choice == "always")
                        .then(|| tool_name.unwrap_or("tool").to_string()),
                })
            }
            SessionDriver::Agy(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                Ok(AnswerOutcome::default())
            }
            SessionDriver::Muse(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                Ok(AnswerOutcome {
                    interrupts_turn: false,
                    session_grant: openremote_muse::grants_more(choice, request)
                        .then(|| tool_name.unwrap_or("tool").to_string()),
                })
            }
            SessionDriver::Freehand(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                Ok(openremote_acp::answer_outcome(choice, request, tool_name))
            }
            // The driver's own ask named which choices end the turn and
            // which grant the tool for the chat.
            SessionDriver::Plugin(driver) => {
                driver.answer(harness_ref, choice, request, tool_name).await
            }
            SessionDriver::Acp(driver) => {
                driver.answer(harness_ref, choice, request).await?;
                Ok(openremote_acp::answer_outcome(choice, request, tool_name))
            }
        }
    }

    /// End an App no message ever reached, with what it already saved.
    pub async fn discard(&mut self) {
        if let SessionDriver::Opencode(driver) = self {
            driver.forget_session().await;
        }
        let _ = self.shutdown().await;
    }

    pub async fn shutdown(&mut self) -> Result<Option<i32>, DriverError> {
        match self {
            SessionDriver::Claude(driver) => driver.shutdown().await,
            SessionDriver::Codex(driver) => driver.shutdown().await,
            SessionDriver::Grok(driver) => driver.shutdown().await,
            SessionDriver::Pi(driver) => driver.shutdown().await,
            SessionDriver::Opencode(driver) => driver.shutdown().await,
            SessionDriver::Agy(driver) => driver.shutdown().await,
            SessionDriver::Muse(driver) => driver.shutdown().await,
            SessionDriver::Freehand(driver) => driver.shutdown().await,
            SessionDriver::Plugin(driver) => driver.shutdown().await,
            SessionDriver::Acp(driver) => driver.shutdown().await,
        }
    }

    /// Whether this driver runs one process per prompt (grok and agy print
    /// mode) instead of steering one long-lived process: a second prompt
    /// while the turn is open would spawn a second process, replace the
    /// first Child un-killed, and interleave two turns' frames under the
    /// newest turn number. The supervisor gates prompts on this flag - the
    /// driver advertises its own semantics, so no call site matches
    /// harness ids.
    pub fn per_prompt_process(&self) -> bool {
        match self {
            SessionDriver::Grok(_) | SessionDriver::Agy(_) => true,
            // A plugin's manifest says; one prompt at a time unless it says
            // otherwise.
            SessionDriver::Plugin(driver) => driver.per_prompt_process(),
            _ => false,
        }
    }

    /// Whether a prompt goes to the App on its command line, which the
    /// system caps, so what RMA adds to it is held smaller. Grok reads its
    /// prompt from a file and Antigravity from its input, though each runs
    /// once per prompt. A plugin's manifest says.
    pub fn prompt_on_argv(&self) -> bool {
        match self {
            SessionDriver::Plugin(driver) => driver.prompt_on_argv(),
            _ => false,
        }
    }

    /// Whether a message sent while a turn is working lands inside that
    /// turn: the harness folds it into the run in progress and closes the
    /// whole thing with one result. Claude does (seen live on 2.1.300);
    /// codex does by design (`turn/steer`); pi does with the
    /// `streamingBehavior: "steer"` its driver puts on every prompt, which
    /// queues the message into the run, and the run settles once (read in
    /// pi 1.4.0's rpc docs and its own prompt code, not yet on a live run);
    /// Muse does by design (`turn/steer`).
    /// The supervisor files such a message under the running turn instead
    /// of opening a new one that would never complete. Opencode stays out
    /// until its own mid-turn behavior is verified on a real install.
    pub fn steers_mid_turn(&self) -> bool {
        match self {
            SessionDriver::Claude(_)
            | SessionDriver::Codex(_)
            | SessionDriver::Pi(_)
            | SessionDriver::Muse(_) => true,
            SessionDriver::Plugin(driver) => driver.steers_mid_turn(),
            _ => false,
        }
    }
}

impl Backend {
    /// Codex's spawn runs its app-server handshake before returning; the
    /// claude transport boots without one. Both land on the same shape.
    pub async fn spawn(
        &self,
        opts: SpawnOptions,
    ) -> Result<(SessionDriver, mpsc::Receiver<DriverEvent>), DriverError> {
        // The one place every App starts from: only Codex can hold the limit.
        if opts.folder_limit.is_some() && !matches!(self, Backend::Codex(_)) {
            return Err(DriverError::Limited(
                "This bot is limited to its folder, and this App can't do that. Choose Codex for it, or turn the limit off.".into(),
            ));
        }
        if let Some(endpoint) = opts.endpoint.as_ref() {
            // Each driver refuses a connection made for another App, and an ACP
            // App other than Kilo Code refuses them all.
            let refuses = matches!(
                self,
                Backend::Grok(_) | Backend::Agy(_) | Backend::Muse(_) | Backend::Plugin(_)
            );
            if refuses {
                return Err(DriverError::Harness(format!(
                    "this App can't use '{}' yet",
                    endpoint.endpoint_name
                )));
            }
        }
        match self {
            Backend::Claude(resolution) => {
                let (driver, rx) = openremote_claude::Driver::spawn(resolution, opts)?;
                Ok((SessionDriver::Claude(driver), rx))
            }
            Backend::Codex(resolution) => {
                let (driver, rx) = openremote_codex::Driver::spawn(resolution, opts).await?;
                Ok((SessionDriver::Codex(driver), rx))
            }
            Backend::Grok(resolution) => {
                let (driver, rx) = openremote_grok::Driver::spawn(resolution, opts)?;
                Ok((SessionDriver::Grok(driver), rx))
            }
            Backend::Pi(resolution) => {
                let (driver, rx) = openremote_pi::Driver::spawn(resolution, opts).await?;
                Ok((SessionDriver::Pi(driver), rx))
            }
            Backend::Opencode(resolution) => {
                let (driver, rx) = openremote_opencode::Driver::spawn(resolution, opts).await?;
                Ok((SessionDriver::Opencode(driver), rx))
            }
            Backend::Agy(resolution) => {
                let (driver, rx) = openremote_agy::Driver::spawn(resolution, opts)?;
                Ok((SessionDriver::Agy(driver), rx))
            }
            Backend::Muse(resolution) => {
                let (driver, rx) = openremote_muse::Driver::spawn(resolution, opts).await?;
                Ok((SessionDriver::Muse(driver), rx))
            }
            Backend::Freehand(target) => {
                let (driver, rx) = crate::freehand::spawn(target, opts).await?;
                Ok((SessionDriver::Freehand(driver), rx))
            }
            Backend::Plugin(plugin) => {
                let (driver, rx) = PluginDriver::spawn(&plugin.spec, opts).await?;
                Ok((SessionDriver::Plugin(driver), rx))
            }
            Backend::Acp(acp) => {
                let (driver, rx) =
                    openremote_acp::Driver::spawn(&acp.config, &acp.resolution, opts).await?;
                Ok((SessionDriver::Acp(driver), rx))
            }
        }
    }

    /// The models this harness advertises, in its own words, with the
    /// probe's failure kept apart from the answer. `Ok(None)` = the
    /// harness doesn't advertise through us (a real answer; the console's
    /// slot stays reserved); `Ok(Some(list))` = the probe answered, an
    /// empty list included (the harness advertises no models); `Err` =
    /// the probe failed (not signed in, a CLI slow to boot, a spawn
    /// failure) - a non-fact the caller must not dress up as an empty
    /// advertisement, the same way `signed_in` keeps `None` for a probe
    /// that could not ask.
    /// What this harness offers a composer in `cwd`: its commands and its
    /// agents, in its own words, with the installed plugins loaded where
    /// it loads them. `Ok(None)` = the harness lists nothing through us
    /// before a chat runs (grok and Antigravity); their own commands still
    /// run when typed, and grok names them on each chat's init, which the
    /// composer keeps for the next ask in that folder.
    pub async fn commands(
        &self,
        cwd: &std::path::Path,
        plugin_dirs: &[PathBuf],
    ) -> Result<Option<openremote_harness::CommandCatalog>, DriverError> {
        match self {
            // The SDK's initialize handshake, run in the chat's folder with
            // the plugins as `--plugin-dir`.
            Backend::Claude(resolution) => {
                openremote_claude::driver::commands(resolution, cwd, plugin_dirs)
                    .await
                    .map(Some)
            }
            // Codex's own skills/list, without starting a thread.
            Backend::Codex(resolution) => {
                openremote_codex::commands(resolution, cwd).await.map(Some)
            }
            // Pi's own get_commands.
            Backend::Pi(resolution) => openremote_pi::commands(resolution, cwd).await.map(Some),
            // OpenCode's own GET /command and GET /agent.
            Backend::Opencode(resolution) => openremote_opencode::commands(resolution, cwd)
                .await
                .map(Some),
            // Muse's skill/list.
            Backend::Muse(resolution) => openremote_muse::commands(resolution, cwd).await.map(Some),
            // A plugin driver that declares `"commands": true` answers
            // `--commands <folder>`; any other lists nothing through us.
            Backend::Plugin(plugin) => crate::plugin_driver::commands(&plugin.spec, cwd).await,
            Backend::Grok(_) | Backend::Agy(_) | Backend::Freehand(_) | Backend::Acp(_) => Ok(None),
        }
    }

    /// Whether this harness loads the installed plugins today (claude, by
    /// `--plugin-dir`). The others show a plugin's commands dimmed until
    /// plugins reach every harness.
    pub fn runs_plugins(&self) -> bool {
        matches!(self, Backend::Claude(_))
    }

    /// Make the harness's own conversation `conversation` resumable from
    /// `folder`, the chat's new folder, where the harness can follow it
    /// there. `false` means it can't: the chat starts a fresh conversation
    /// in the new folder, seeded with the chat so far. `account` is the
    /// folder of the added account the chat runs on (none: the existing
    /// sign-in). Reads and copies files - run it off the async threads.
    pub fn follow_conversation(
        &self,
        conversation: &str,
        folder: &std::path::Path,
        account: Option<&std::path::Path>,
    ) -> bool {
        match self {
            // claude files conversations under the folder they ran in; a
            // copy in the new folder's directory is what `--resume` finds.
            Backend::Claude(_) => {
                let config = account
                    .map(std::path::Path::to_path_buf)
                    .or_else(openremote_claude::conversations::config_dir);
                config.is_some_and(|config| {
                    openremote_claude::conversations::carry(&config, conversation, folder).is_ok()
                })
            }
            // Codex keeps its threads in one place, and thread/resume
            // takes the chat's new folder as the thread's cwd.
            Backend::Codex(_) => true,
            // Pi keeps its sessions inside the chat's own folder (its
            // `--session-dir`), OpenCode files them by project, and grok's,
            // Antigravity's and a plugin harness's own storage is unknown
            // here: none of them is known to find a conversation from
            // another folder. Muse resumes one only in the folder it began in.
            Backend::Pi(_)
            | Backend::Opencode(_)
            | Backend::Grok(_)
            | Backend::Agy(_)
            | Backend::Muse(_)
            | Backend::Freehand(_)
            | Backend::Plugin(_)
            | Backend::Acp(_) => false,
        }
    }

    pub async fn models(&self) -> Result<Option<Vec<ModelDescriptor>>, DriverError> {
        match self {
            Backend::Claude(resolution) => {
                // The SDK's initialize handshake - its `models` array is the
                // list the CLI's own /model picker serves.
                openremote_claude::driver::models(resolution)
                    .await
                    .map(Some)
            }
            Backend::Codex(resolution) => openremote_codex::models(resolution).await.map(Some),
            // Grok's own cache of its models endpoint - its names, its
            // effort words. Grok refetches the cache; we read it. No
            // probe runs here, so there is no failure to keep apart.
            Backend::Grok(_) => Ok(Some(openremote_grok::config::catalog())),
            // Pi's rpc `get_available_models`: lists models across all signed-in
            // and custom providers (empty list until a provider is configured).
            Backend::Pi(resolution) => openremote_pi::models(resolution).await.map(Some),
            // OpenCode's GET /api/model. The pick word is provider/id;
            // the session reports id, which rides resolved_model.
            Backend::Opencode(resolution) => {
                openremote_opencode::models(resolution).await.map(Some)
            }
            // Antigravity's `agy models` prints its own catalog (TSV).
            Backend::Agy(resolution) => openremote_agy::driver::models(resolution).await.map(Some),
            // Muse's model/list, for the login it runs on.
            Backend::Muse(resolution) => {
                openremote_muse::models_on(resolution, None).await.map(Some)
            }
            // Microsoft Freehand: `freehand models` (empty list until a provider is ready).
            Backend::Freehand(target) => crate::freehand::models(target).await.map(Some),
            // A plugin declares its catalog in the manifest, in the harness's
            // own words. `None` keeps the slot reserved.
            Backend::Plugin(plugin) => Ok(plugin.spec.models.clone()),
            Backend::Acp(acp) if acp.config.id == crate::kilo::ID => {
                crate::kilo::models(&acp.resolution).await.map(Some)
            }
            Backend::Acp(_) => Ok(None),
        }
    }

    /// The model a fresh chat on this harness will run, from the harness's
    /// own config - its words, replaced by the wire's first-turn truth.
    /// `None` = nothing honest to say pre-send (the slot stays reserved).
    /// `account` is the folder of the added account the chat runs on. Only
    /// Claude Code's own settings there are read. Another App says nothing,
    /// because its config here is the existing sign-in's.
    pub fn default_model(
        &self,
        account: Option<&std::path::Path>,
    ) -> Option<(String, Option<String>)> {
        match self {
            // Claude's own priority chain (pick → env → settings.json →
            // default env), verified against its docs; the wire names the
            // session's model only at the first turn's init, so this reads
            // config alone. Where config is silent, the catalog's own
            // `default` alias is the fact - the console holds that catalog
            // and pins it as the create-time pick (a probe per create
            // would price every chat).
            Backend::Claude(_) => openremote_claude::config::configured_model(None, account)
                .map(|model| (model, None)),
            // A plugin's comes from its manifest, whoever is signed in.
            Backend::Plugin(plugin) => plugin.spec.default_model.clone().map(|model| (model, None)),
            _ if account.is_some() => None,
            Backend::Codex(_) => None, // the thread/start echo at create is the fact
            // Grok's config.toml [models] table: default + its own effort.
            Backend::Grok(_) => openremote_grok::config::default_model(),
            Backend::Pi(_) => openremote_pi::config::default_model(),
            // OpenCode's /api/model is a catalog, not a current-model
            // answer (observed live) - nothing pre-send; the first
            // step-start reports the model.
            Backend::Opencode(_) => None,
            // Muse says so when the chat starts.
            Backend::Muse(_) => None,
            // Antigravity's own settings file - the same source its
            // banner shows, verbatim (the effort rides inside the name).
            Backend::Agy(_) => openremote_agy::config::default_model().map(|m| (m, None)),
            Backend::Freehand(target) => crate::freehand::native_default_model(target),
            Backend::Acp(_) => None,
        }
    }
}

/// The answer for an App that is not installed, or that has no accounts.
pub(crate) const NO_ACCOUNTS_HERE: &str = "This App can't use added accounts on this machine.";

struct RegistryEntry {
    harness: Harness,
    backend: Option<Backend>,
}

impl RegistryEntry {
    /// How the App runs on added accounts. A plugin's own manifest says so.
    fn account_app(&self) -> Option<Arc<dyn AccountApp>> {
        match &self.backend {
            Some(Backend::Plugin(plugin)) => apps::of_plugin(&plugin.spec),
            _ if self.harness.plugin.is_some() => None,
            _ => apps::adapter(&self.harness.id),
        }
    }
}

/// Said where the only Codex is one the system will not start for RMA.
const CODEX_REFUSED: &str = "This computer doesn’t let RMA run the Codex that is on it, such as the one in the ChatGPT app. Install Codex here to use it in RMA. Your sign-in stays.";

pub struct HarnessRegistry {
    entries: Vec<RegistryEntry>,
    /// The overrides this registry was probed with - an install re-probes
    /// with the same ones.
    overrides: HashMap<String, PathBuf>,
    /// The Node.js pi would run on, by its own `--version` - whether pi's
    /// install needs a runtime set up first.
    node_version: Option<String>,
    /// Apps never asked about themselves: which program they are, whether
    /// they run, or the version their features hang on is still a guess.
    unconfirmed: HashSet<String>,
    /// Codex has not said whether it takes managed accounts.
    accounts_unknown: bool,
    /// Codex was asked about itself since RMA started.
    codex_asked: bool,
    /// What the rows were filled in from.
    checks: Checks,
    /// When the check behind this began (see `Supervisor::put_registry`).
    pub(crate) stamp: u64,
}

/// Whether the row is an ACP App of the person's own, which has no accounts,
/// under whatever ID they gave it.
fn added_by_hand(entry: &RegistryEntry) -> bool {
    entry.backend.as_ref().is_some_and(is_own_acp)
}

/// Whether it runs an ACP App of the person's own.
pub(crate) fn is_own_acp(backend: &Backend) -> bool {
    matches!(backend, Backend::Acp(acp) if !acp.config.is_known_app())
}

/// What each built-in driver actually reads. Fast is the version's fact;
/// the rest are the driver's own code paths, not a guess from the console.
/// Attachments are pictures sent with a message: claude takes base64 image
/// blocks in its stream-json user message, codex local image files as turn
/// input, pi base64 `images` on its rpc prompt, and OpenCode v2 inline files.
/// This describes the transport, not the selected model's capabilities.
fn honors(id: &str, version: Option<&str>) -> openremote_core::HarnessHonors {
    let fast = fast_supported(id, version);
    match id {
        "claude" => openremote_core::HarnessHonors {
            effort: true,
            fast,
            mcp: true,
            plugins: true,
            tools: true,
            attachments: true,
            folder_limit: false,
            titles: true,
        },
        "codex" => openremote_core::HarnessHonors {
            effort: true,
            fast,
            mcp: true,
            plugins: false,
            tools: true,
            attachments: true,
            folder_limit: codex_keeps_to_folder(version),
            titles: true,
        },
        "grok" => openremote_core::HarnessHonors {
            effort: true,
            fast,
            mcp: false,
            plugins: false,
            tools: false,
            attachments: true,
            folder_limit: false,
            titles: false,
        },
        "pi" => openremote_core::HarnessHonors {
            effort: true,
            fast,
            // Its MCP support, and the way to add servers for one run.
            mcp: version.is_some_and(|v| version_at_least(v, (0, 99, 0))),
            plugins: false,
            tools: false,
            attachments: true,
            folder_limit: false,
            titles: true,
        },
        "opencode" => openremote_core::HarnessHonors {
            effort: true,
            mcp: true,
            attachments: version.is_some_and(|v| version_at_least(v, (2, 0, 0))),
            titles: version.is_some_and(|v| version_at_least(v, (2, 0, 0))),
            ..Default::default()
        },
        // Antigravity's effort rides in the model id; prompt images travel as
        // base64 blocks over stream-json stdin.
        "agy" => openremote_core::HarnessHonors {
            attachments: true,
            ..Default::default()
        },
        "muse" => openremote_core::HarnessHonors {
            effort: true,
            mcp: true,
            tools: true,
            attachments: true,
            ..Default::default()
        },
        crate::kilo::ID => openremote_core::HarnessHonors {
            attachments: true,
            effort: true,
            ..acp_honors()
        },
        _ if openremote_acp::apps::find(id).is_some() => openremote_core::HarnessHonors {
            // The driver also checks promptCapabilities.image at session start.
            attachments: id != "cursor-agent",
            // Devin does not consume session/new MCP descriptors.
            mcp: id != "devin",
            ..Default::default()
        },
        crate::freehand::ID => openremote_core::HarnessHonors {
            effort: true,
            fast: false,
            mcp: true,
            plugins: false,
            tools: false,
            attachments: true,
            folder_limit: false,
            titles: false,
        },
        _ => openremote_core::HarnessHonors::default(),
    }
}

/// Whether to offer the folder limit for Codex here: the first version it was
/// checked with, and on Windows a build that can isolate a process. Every
/// limited start still tests it (`folder_limit.rs` in openremote-codex).
fn codex_keeps_to_folder(version: Option<&str>) -> bool {
    version.is_some_and(|version| version_at_least(version, (0, 179, 0)))
        && openremote_machine::isolates_processes()
}

/// A plugin harness declares no honors object. Its models' own effort tiers
/// say whether an effort picker exists; its manifest's `fast`, `mcp` and
/// `attachments` say whether the driver reads those. Nothing else is claimed.
fn plugin_honors(spec: &HarnessSpec) -> openremote_core::HarnessHonors {
    let effort = spec.models.as_ref().is_some_and(|models| {
        models
            .iter()
            .any(|model| !model.reasoning_efforts.is_empty())
    });
    openremote_core::HarnessHonors {
        effort,
        fast: spec.traits.fast,
        mcp: spec.traits.mcp,
        tools: spec.traits.takes_openremote_tools(),
        attachments: spec.traits.attachments,
        ..Default::default()
    }
}

/// Capabilities an ACP app honors at spawn before its `initialize` handshake
/// runs. `session/new` always forwards `mcpServers`; image prompt support is
/// negotiated per agent during `initialize`, so it is not claimed up front.
fn acp_honors() -> openremote_core::HarnessHonors {
    openremote_core::HarnessHonors {
        mcp: true,
        ..Default::default()
    }
}

/// Load and validate declarative ACP configs from `<data_dir>/acp-harnesses.json`.
///
/// Missing config files yield an empty list.
pub fn load_acp_harnesses(
    data_dir: &std::path::Path,
) -> Result<Vec<openremote_acp::AcpHarnessConfig>, openremote_acp::ConfigError> {
    openremote_acp::load_from_data_dir(data_dir)
}

fn harness_from(id: &str, name: &str, resolution: &Resolution, version: Option<&str>) -> Harness {
    Harness {
        id: id.to_string(),
        name: name.to_string(),
        plugin: None,
        problem: None,
        path: match resolution {
            Resolution::Executable(p) => Some(p.display().to_string()),
            Resolution::NodeScript { node, script } => {
                Some(format!("{} {}", node.display(), script.display()))
            }
            Resolution::Unavailable => None,
        },
        version: version.map(String::from),
        available: resolution.is_available(),
        enabled: true,
        fast_supported: fast_supported(id, version),
        prompt_suggestions: prompt_suggestions_supported(id, version).then_some(true),
        honors: honors(id, version),
        signed_in: None,
        app_accounts_supported: false,
        app_accounts: None,
        codex_installs: None,
        using_api_key: false,
        default_model: None,
        default_effort: None,
        custom_endpoint_supported: custom_endpoint_supported(id),
        permission_modes: if id == crate::kilo::ID {
            crate::kilo::modes()
        } else {
            permission_modes(id).to_vec()
        },
        default_permission: default_permission(id).map(String::from),
        // A built-in harness keeps its list in code, which is always the
        // build's own; nothing on this machine captured it.
        models_captured_at: None,
        settings_live: id == crate::kilo::ID,
        latest_version: None,
        update_available: false,
        updating: false,
        update_command: None,
        icon_data_url: None,
    }
}

impl HarnessRegistry {
    /// No harnesses at all, and nothing probed: a device that drives the
    /// user's machines and runs nothing itself (the Android app).
    pub fn none() -> Self {
        Self {
            entries: Vec::new(),
            overrides: HashMap::new(),
            node_version: None,
            unconfirmed: HashSet::new(),
            accounts_unknown: false,
            codex_asked: false,
            checks: Checks::default(),
            stamp: 0,
        }
    }

    /// One harness, as if a probe had found it at `version`.
    #[cfg(test)]
    pub(crate) fn found(id: &str, version: Option<&str>) -> Self {
        Self {
            entries: vec![RegistryEntry {
                harness: harness_from(id, id, &Resolution::Unavailable, version),
                backend: None,
            }],
            ..Self::none()
        }
    }

    #[cfg(test)]
    pub(crate) fn offered_for_test(mut self) -> Self {
        for entry in &mut self.entries {
            entry.harness.available = true;
        }
        self.describe_accounts();
        self
    }

    /// The same App, run by `program`.
    #[cfg(test)]
    pub(crate) fn run_by_for_test(mut self, program: PathBuf) -> Self {
        for entry in &mut self.entries {
            entry.backend = Some(Backend::Claude(Resolution::Executable(program.clone())));
        }
        self
    }

    #[cfg(test)]
    pub(crate) fn unconfirmed_for_test(mut self, id: &str) -> Self {
        self.unconfirmed.insert(id.to_string());
        self
    }

    /// Probe every supported harness. `overrides` maps harness ids to
    /// binaries (e2e points them at fixture agents) and is authoritative
    /// where given. `plugins` are the harnesses installed plugins declare.
    /// One bounded probe per harness runs in parallel, and this waits for
    /// them all: the daemon's own start uses [`Self::build`] instead.
    pub async fn probe(overrides: &HashMap<String, PathBuf>, plugins: &[HarnessSpec]) -> Self {
        Self::probe_with_acp(overrides, plugins, &[]).await
    }

    /// Probe built-in harnesses, plugin harnesses, and declarative ACP entries
    /// loaded from `<data_dir>/acp-harnesses.json`.
    pub async fn probe_with_acp(
        overrides: &HashMap<String, PathBuf>,
        plugins: &[HarnessSpec],
        acp: &[openremote_acp::AcpHarnessConfig],
    ) -> Self {
        let found = Found::look(overrides, plugins, acp, None);
        Self::probe_found(&found, Checks::default()).await
    }

    /// Ask every App in `found`, all at once. `known` stands for what is not
    /// asked: Freehand inside a WSL that is not running.
    pub(crate) async fn probe_found(found: &Found, known: Checks) -> Self {
        let checks = app_checks::run(found, known, None, usize::MAX, None, |_| {}).await;
        Self::build(found, &checks)
    }

    /// The registry these programs and these facts make. Starts no program,
    /// so the daemon can serve from it at once; what nobody asked yet is
    /// unknown, and an App that is only waiting to be asked is offered.
    pub fn build(found: &Found, checks: &Checks) -> Self {
        let overrides = &found.overrides;
        let plugins = &found.plugins;
        let mut unconfirmed = HashSet::new();
        let (opencode, opencode_confirmed) = found.opencode(checks);
        if !opencode_confirmed {
            unconfirmed.insert("opencode".to_string());
        }
        let (freehand, freehand_confirmed) = found.freehand(checks);
        if !freehand_confirmed {
            unconfirmed.insert(crate::freehand::ID.to_string());
        }
        let facts = |id: &str, resolution: &Resolution| {
            checks
                .facts(id, &app_checks::program(resolution))
                .filter(|_| resolution.is_available())
                .cloned()
        };
        let codex = facts("codex", &found.codex);
        let codex_asked = codex.as_ref().is_some_and(|codex| codex.asked);
        let codex_accounts = codex.and_then(|codex| codex.accounts);
        let node = facts(NODE, &found.node);
        if found.node.is_available() && node.is_none() {
            unconfirmed.insert(NODE.to_string());
        }

        let mut entries = Vec::new();
        let mut push = |id: &str, name: &str, resolution: &Resolution| {
            let asked = facts(id, resolution);
            if asked.is_none() && resolution.is_available() {
                unconfirmed.insert(id.to_string());
            }
            let facts = asked.unwrap_or_default();
            let backend = if resolution.is_available() {
                Some(match id {
                    "claude" => Backend::Claude(resolution.clone()),
                    "codex" => Backend::Codex(resolution.clone()),
                    "grok" => Backend::Grok(resolution.clone()),
                    "pi" => Backend::Pi(resolution.clone()),
                    "opencode" => Backend::Opencode(resolution.clone()),
                    "agy" => Backend::Agy(resolution.clone()),
                    "muse" => Backend::Muse(resolution.clone()),
                    crate::kilo::ID => Backend::Acp(Box::new(AcpBackend {
                        config: crate::kilo::config(),
                        resolution: resolution.clone(),
                    })),
                    _ => unreachable!("unknown built-in App {id}"),
                })
            } else {
                None
            };
            let mut harness = harness_from(id, name, resolution, facts.version.as_deref());
            harness.signed_in = facts.signed_in;
            harness.using_api_key = facts.using_api_key;
            entries.push(RegistryEntry { harness, backend });
        };
        push("claude", "Claude Code", &found.claude);
        push("codex", "Codex", &found.codex);
        push("grok", "Grok Build", &found.grok);
        push("pi", "Pi Agent", &found.pi);
        push("opencode", "OpenCode", &opencode);
        push("agy", "Antigravity", &found.agy);
        push(crate::kilo::ID, crate::kilo::NAME, &found.kilo);
        push("muse", "Muse Code", &found.muse);
        for entry in entries.iter_mut().filter(|e| e.harness.id == "codex") {
            entry.harness.codex_installs = found.codex_to_choose(checks);
        }
        // There, and of no use: without this the row would only say "Not
        // installed" to somebody who has the ChatGPT app.
        if !found.codex.is_available() && !openremote_codex::that_cannot_start().is_empty() {
            for entry in entries.iter_mut().filter(|e| e.harness.id == "codex") {
                entry.harness.problem = Some(CODEX_REFUSED.into());
            }
        }
        {
            let path = freehand.display_path();
            let facts = path
                .as_deref()
                .and_then(|path| checks.facts(crate::freehand::ID, path))
                .cloned()
                .unwrap_or_default();
            let mut freehand_harness = harness_from(
                crate::freehand::ID,
                crate::freehand::NAME,
                &Resolution::Unavailable,
                facts.version.as_deref(),
            );
            freehand_harness.available = freehand.is_available();
            freehand_harness.path = path;
            freehand_harness.signed_in = facts.signed_in;
            freehand_harness.using_api_key = facts.using_api_key;
            entries.push(RegistryEntry {
                harness: freehand_harness,
                backend: freehand
                    .is_available()
                    .then_some(Backend::Freehand(freehand)),
            });
        }
        for app in &found.built_in_acp {
            let id = &app.config.id;
            let version = facts(id, &app.resolution).and_then(|facts| facts.version);
            let mut harness =
                harness_from(id, &app.config.label, &app.resolution, version.as_deref());
            harness.settings_live = true;
            entries.push(RegistryEntry {
                backend: harness
                    .available
                    .then(|| Backend::Acp(Box::new(app.clone()))),
                harness,
            });
        }
        for entry in &mut entries {
            entry.harness.app_accounts_supported = entry.harness.id == "codex"
                && entry.harness.available
                && codex_accounts.unwrap_or(checks.has_accounts);
            // The pre-send model fact rides with the harness - the
            // harness's own config, its words (a fixture is not the
            // harness; its slots stay silent).
            if !overrides.contains_key(&entry.harness.id) {
                if let Some(backend) = entry.backend.as_ref() {
                    if let Some((model, effort)) = backend.default_model(None) {
                        entry.harness.default_model = Some(model);
                        entry.harness.default_effort = effort;
                    }
                }
            }
        }

        // Plugin harnesses: their drivers answer one bounded `--probe`
        // each, and that answer is the row. Until it comes, a driver that is
        // where the plugin says is taken at its word. A duplicate id
        // never shadows a built-in or an earlier plugin; the later one is
        // listed with the reason instead of silently disappearing.
        for spec in plugins {
            let driver = spec.driver.display().to_string();
            let asked = checks.facts(&app_checks::plugin_key(spec), &driver);
            let answer = asked.cloned().unwrap_or_else(|| app_checks::AppFacts {
                usable: spec.problem.is_none(),
                ..Default::default()
            });
            let duplicate = entries.iter().any(|entry| entry.harness.id == spec.id);
            if asked.is_none() && !duplicate {
                unconfirmed.insert(spec.id.clone());
            }
            let mut problem = spec.problem.clone().or_else(|| answer.problem.clone());
            if duplicate {
                problem = Some(format!(
                    "another harness on this machine already uses the id '{}'",
                    spec.id
                ));
            } else if !answer.usable && problem.is_none() {
                problem = Some("the plugin's harness driver is not usable".into());
            }
            let available = answer.usable && !duplicate;
            entries.push(RegistryEntry {
                harness: Harness {
                    id: spec.id.clone(),
                    name: spec.name.clone(),
                    plugin: Some(spec.plugin.clone()),
                    problem,
                    path: available.then_some(driver),
                    version: answer.version,
                    available,
                    enabled: spec.enabled,
                    fast_supported: spec.traits.fast,
                    prompt_suggestions: spec.traits.prompt_suggestions.then_some(true),
                    honors: plugin_honors(spec),
                    signed_in: answer.signed_in,
                    app_accounts_supported: false,
                    app_accounts: None,
                    codex_installs: None,
                    using_api_key: false,
                    default_model: spec.default_model.clone(),
                    default_effort: None,
                    custom_endpoint_supported: false,
                    permission_modes: spec.traits.permission_modes.clone(),
                    default_permission: spec.traits.default_permission.clone(),
                    // A plugin harness's list is measured: the driver's
                    // capture beats the manifest, and the stamp says when.
                    models_captured_at: spec.models_captured_at,
                    settings_live: spec.settings_live,
                    latest_version: None,
                    update_available: false,
                    updating: false,
                    update_command: None,
                    icon_data_url: spec.icon.clone(),
                },
                backend: available
                    .then(|| Backend::Plugin(Box::new(PluginBackend { spec: spec.clone() }))),
            });
        }

        for (index, acp) in found.acp.iter().enumerate() {
            let (config, resolution) = (&acp.config, &acp.resolution);
            let version = facts(&app_checks::acp_key(index, &config.id), resolution)
                .and_then(|facts| facts.version);
            let duplicate = entries.iter().any(|entry| entry.harness.id == config.id);
            let problem = match &acp.valid {
                Err(reason) => Some(reason.clone()),
                Ok(()) if duplicate => Some(format!(
                    "another App on this machine already uses the id '{}'",
                    config.id
                )),
                Ok(()) if !resolution.is_available() => Some(format!(
                    "the configured command '{}' was not found",
                    config.command
                )),
                Ok(()) => None,
            };
            let available = problem.is_none() && resolution.is_available();
            let path = match resolution {
                Resolution::Executable(p) if available => Some(p.display().to_string()),
                Resolution::NodeScript { node, script } if available => {
                    Some(format!("{} {}", node.display(), script.display()))
                }
                _ => None,
            };
            entries.push(RegistryEntry {
                harness: Harness {
                    id: config.id.clone(),
                    name: config.label.clone(),
                    plugin: None,
                    problem,
                    path,
                    version,
                    available,
                    enabled: true,
                    fast_supported: false,
                    prompt_suggestions: None,
                    honors: acp_honors(),
                    signed_in: None,
                    app_accounts_supported: false,
                    app_accounts: None,
                    codex_installs: None,
                    using_api_key: false,
                    default_model: None,
                    default_effort: None,
                    custom_endpoint_supported: false,
                    permission_modes: Vec::new(),
                    default_permission: None,
                    models_captured_at: None,
                    settings_live: true,
                    latest_version: None,
                    update_available: false,
                    updating: false,
                    update_command: None,
                    icon_data_url: None,
                },
                backend: available.then(|| {
                    Backend::Acp(Box::new(AcpBackend {
                        config: config.clone(),
                        resolution: resolution.clone(),
                    }))
                }),
            });
        }

        let mut registry = Self {
            entries,
            overrides: overrides.clone(),
            node_version: node.and_then(|node| node.version),
            unconfirmed,
            accounts_unknown: found.codex.is_available() && codex_accounts.is_none(),
            codex_asked,
            checks: checks.clone(),
            stamp: 0,
        };
        registry.describe_accounts();
        registry
    }

    /// Fills in each row's added accounts.
    fn describe_accounts(&mut self) {
        for index in 0..self.entries.len() {
            let entry = &self.entries[index];
            let harness = &entry.harness;
            let described = entry
                .account_app()
                .filter(|_| harness.available && !added_by_hand(entry))
                .map(|app| {
                    let reason = self.no_accounts(app.as_ref(), harness);
                    // A Codex nobody asked yet is not promised to a console.
                    // One that was asked and said nothing is offered: only a
                    // known no takes its sign-ins away.
                    let check = (app.id() == "codex"
                        && reason.is_none()
                        && !harness.app_accounts_supported)
                        .then_some(if self.codex_asked {
                            AccountCheck::Unanswered
                        } else {
                            AccountCheck::Pending
                        });
                    let supported = reason.is_none() && check != Some(AccountCheck::Pending);
                    HarnessAccounts {
                        check,
                        ..apps::describe(app.as_ref(), supported, reason)
                    }
                });
            self.entries[index].harness.app_accounts = described;
        }
    }

    /// Why the installed App cannot have added accounts. A known no only,
    /// never a not yet.
    fn no_accounts(&self, app: &dyn AccountApp, harness: &Harness) -> Option<String> {
        if app.id() == "codex" && !harness.app_accounts_supported && !self.accounts_unknown {
            return Some("Update Codex to add accounts.".into());
        }
        app.unsupported(harness.version.as_deref())
    }

    /// Whether this App was never asked about itself: a chat that needs it
    /// waits for the answer.
    pub fn unconfirmed(&self, id: &str) -> bool {
        self.unconfirmed.contains(id)
    }

    /// Whether Codex was asked about itself and left something unanswered. A
    /// Codex given by path, a test's, says what it says.
    pub(crate) fn codex_is_silent(&self) -> bool {
        self.codex_asked
            && !self.overrides.contains_key("codex")
            && (self.accounts_unknown
                || self.entries.iter().any(|entry| {
                    entry.harness.id == "codex"
                        && entry.harness.available
                        && entry.harness.version.is_none()
                }))
    }

    /// Whether nothing the user could notice is missing from the rows. A
    /// Freehand nobody looked for does not count: every Windows has a
    /// `wsl.exe`, and most have nothing running in it to look into.
    pub(crate) fn is_complete(&self) -> bool {
        self.unconfirmed.iter().all(|id| id == crate::freehand::ID)
            && !self.accounts_unknown
            && self
                .entries
                .iter()
                .all(|e| !e.harness.available || e.harness.version.is_some())
    }

    /// How the App runs on added accounts, if RMA or its plugin knows.
    pub(crate) fn account_app(&self, id: &str) -> Option<Arc<dyn AccountApp>> {
        match self.entries.iter().find(|entry| entry.harness.id == id) {
            Some(entry) => entry.account_app(),
            None => apps::adapter(id),
        }
    }

    /// The plugins' Apps here that can have accounts.
    pub(crate) fn plugin_account_apps(&self) -> Vec<Arc<dyn AccountApp>> {
        self.entries
            .iter()
            .filter(|entry| entry.harness.plugin.is_some())
            .filter_map(RegistryEntry::account_app)
            .collect()
    }

    /// Whether the App can have added accounts here, or the reason to give.
    pub(crate) fn may_have_accounts(&self, app: &dyn AccountApp) -> Result<(), String> {
        let harness = self
            .entries
            .iter()
            .filter(|entry| !added_by_hand(entry))
            .map(|entry| &entry.harness)
            .find(|harness| harness.id == app.id() && harness.available)
            .ok_or(NO_ACCOUNTS_HERE)?;
        self.no_accounts(app, harness).map_or(Ok(()), Err)
    }

    pub(crate) fn checks(&self) -> &Checks {
        &self.checks
    }

    /// The overrides this registry was probed with.
    pub fn overrides(&self) -> &HashMap<String, PathBuf> {
        &self.overrides
    }

    /// Lazy eviction: a spawn failed while the files
    /// this registry resolved are gone - the harness was uninstalled or
    /// moved under us since the probe. The entry keeps its slot and its
    /// facts but stops being offered (no backend) until a re-probe; an
    /// install or a sign-in already re-probes, so the harness comes back
    /// the moment it is really there again.
    pub fn mark_unavailable(&mut self, id: &str) {
        for entry in &mut self.entries {
            if entry.harness.id == id {
                entry.harness.available = false;
                entry.harness.app_accounts = None;
                entry.backend = None;
            }
        }
    }

    /// The App's own sign-in is over, as a chat on it found out.
    pub(crate) fn mark_signed_out(&mut self, id: &str) {
        for entry in &mut self.entries {
            if entry.harness.id == id {
                entry.harness.signed_in = Some(false);
                entry.harness.using_api_key = false;
            }
        }
        self.checks.signed_out(id);
    }

    /// `login`, the App's own, is over: it counts as signed out until it has
    /// another.
    pub(crate) fn refuse_login(&mut self, id: &str, login: String) {
        self.checks.refuse_login(id, login);
        self.mark_signed_out(id);
    }

    /// The App's service takes `login`; false when that was never in doubt.
    pub(crate) fn accept_login(&mut self, id: &str, login: &str) -> bool {
        if !self.checks.accept_login(id, login) {
            return false;
        }
        for entry in &mut self.entries {
            if entry.harness.id == id {
                entry.harness.signed_in = Some(true);
            }
        }
        true
    }

    /// Keep what the registry this one replaces knows of refused logins.
    pub(crate) fn keep_refused_logins(&mut self, current: &Self) {
        for id in self.checks.refused_since(&current.checks) {
            self.mark_signed_out(&id);
        }
    }

    /// Whether a Node.js new enough for pi is on this machine.
    pub fn node_ready(&self) -> bool {
        self.node_version
            .as_deref()
            .is_some_and(|v| version_at_least(v, crate::install::PI_NODE_MIN))
    }

    pub fn harnesses(&self) -> Vec<Harness> {
        self.entries.iter().map(|e| e.harness.clone()).collect()
    }

    pub fn backend(&self, id: &str) -> Option<&Backend> {
        self.entries
            .iter()
            .find(|e| e.harness.id == id && e.harness.available)
            .and_then(|e| e.backend.as_ref())
    }

    /// Whether this harness slot is fixture-backed - the e2e suite
    /// injects binaries through the override map, and a fixture's login
    /// behavior is not a real sign-in. Production probed with no
    /// overrides; nothing there is a fixture.
    pub fn is_fixture(&self, id: &str) -> bool {
        self.overrides.contains_key(id)
    }
}

/// Debug/testing escape hatch: `OPENREMOTE_<HARNESS>_PATH` forces a
/// harness's binary (e.g. a fixture agent) without touching PATH. The
/// override is authoritative - an injected daemon never leaks to the
/// machine's real CLIs.
pub fn env_overrides() -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for (key, value) in std::env::vars_os() {
        let Some(key) = key.to_str() else { continue };
        let Some(rest) = key.strip_prefix("OPENREMOTE_") else {
            continue;
        };
        let Some(harness) = rest.strip_suffix("_PATH") else {
            continue;
        };
        if !harness.is_empty() {
            let id = match harness {
                "CURSOR_AGENT" => "cursor-agent".into(),
                _ => harness.to_ascii_lowercase(),
            };
            map.insert(id, PathBuf::from(value));
        }
    }
    map
}

/// Whether the harness's own fast mode is usable at the probed version:
/// claude's headless `fastMode` needs v2.1.205+, codex's `fast` service
/// tier v0.110.0+. The other harnesses have no fast mode to offer - their
/// chips never render.
fn fast_supported(id: &str, version: Option<&str>) -> bool {
    match (id, version) {
        ("claude", Some(v)) => version_at_least(v, (2, 1, 205)),
        ("codex", Some(v)) => version_at_least(v, (0, 110, 0)),
        _ => false,
    }
}

/// Whether the App can be asked to guess the user's next message. An older
/// Claude Code refuses to start on a flag it does not know, so this is the
/// first version the flag was tried on, and an unread version counts as older.
/// Grok Build has a call for it too, only in an agent mode RMA does not run.
fn prompt_suggestions_supported(id: &str, version: Option<&str>) -> bool {
    id == "claude" && version.is_some_and(|v| version_at_least(v, (2, 1, 357)))
}

/// Custom endpoints ship behind verified per-chat bindings. Claude's child
/// environment carries the endpoint directly; Codex and Grok stay hidden
/// until their harness-native override paths pass the fixture spike.
fn custom_endpoint_supported(id: &str) -> bool {
    matches!(id, "claude")
}

/// Canonical OpenRemote permission modes exposed for every built-in App
/// that supports permission controls. Each driver translates these canonical
/// ids into the underlying App's native CLI flags or protocol fields.
/// Apps with an AI-reviewed Auto mode (Claude Code, Codex, Grok, Antigravity, Muse)
/// also expose `auto`; OpenCode exposes the four base modes; Pi has no
/// interactive approval system and stays empty.
static CANONICAL_MODES_BASE: std::sync::LazyLock<Vec<PermissionWord>> =
    std::sync::LazyLock::new(|| openremote_core::model::canonical_permission_modes(false));

static CANONICAL_MODES_WITH_AUTO: std::sync::LazyLock<Vec<PermissionWord>> =
    std::sync::LazyLock::new(|| openremote_core::model::canonical_permission_modes(true));

/// The modes of an App that runs once for each message and has no way to ask
/// meanwhile: it refuses what it would have asked about.
static MODES_THAT_CANNOT_ASK: std::sync::LazyLock<Vec<PermissionWord>> =
    std::sync::LazyLock::new(|| {
        use openremote_core::model::{PERMISSION_ACCEPT_EDITS, PERMISSION_MANUAL};
        let mut modes = openremote_core::model::canonical_permission_modes(true);
        for mode in &mut modes {
            let says = match mode.word.as_str() {
                PERMISSION_MANUAL => "Refuses what needs permission, as this App can't ask you",
                PERMISSION_ACCEPT_EDITS => "Accepts file edits, refuses what else needs permission",
                _ => continue,
            };
            mode.description = Some(says.into());
        }
        modes
    });

/// Muse Code edits the project's files in every mode that may write, so there
/// is no Accept edits to pick and Manual does not promise more than it does.
static MUSE_MODES: std::sync::LazyLock<Vec<PermissionWord>> = std::sync::LazyLock::new(|| {
    use openremote_core::model::{PERMISSION_ACCEPT_EDITS, PERMISSION_AUTO, PERMISSION_MANUAL};
    let mut modes = openremote_core::model::canonical_permission_modes(true);
    modes.retain(|mode| mode.word != PERMISSION_ACCEPT_EDITS);
    for mode in &mut modes {
        let says = match mode.word.as_str() {
            PERMISSION_MANUAL => "Asks before commands. Muse edits project files without asking.",
            PERMISSION_AUTO => "Muse reviews each step",
            _ => continue,
        };
        mode.description = Some(says.into());
    }
    modes
});

/// The canonical permission mode each App runs when none is explicitly picked.
/// `None` where the App has no permission controls at all (Pi).
fn default_permission(id: &str) -> Option<&'static str> {
    match id {
        "claude" | "grok" | "agy" | "opencode" | "muse" => {
            Some(openremote_core::model::PERMISSION_MANUAL)
        }
        "codex" => Some(openremote_core::model::PERMISSION_ACCEPT_EDITS),
        _ => None,
    }
}

/// The first `d.d.d` run in a CLI's `--version` output, whatever else it
/// prints (`2.1.287 (Claude Code)`, `codex-cli 0.160.0`, …).
fn parse_version(text: &str) -> Option<String> {
    for token in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 3
            && parts
                .iter()
                .take(3)
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(token.to_string());
        }
    }
    None
}

/// Lexicographic `d.d.d` compare, shorter versions padded with zeros.
pub(crate) fn version_at_least(version: &str, min: (u64, u64, u64)) -> bool {
    let parts: Vec<u64> = version
        .split('.')
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .collect();
    let at = |i: usize| parts.get(i).copied().unwrap_or(0);
    (at(0), at(1), at(2)) >= min
}

/// One bounded `--version` run against the resolved CLI - a catalog fact,
/// never a startup gate.
pub(crate) async fn probe_version(resolution: &Resolution) -> Option<String> {
    probe_version_within(resolution, std::time::Duration::from_secs(5))
        .await
        .ok()
        .flatten()
}

/// The same with a limit of the caller's, telling a CLI that was silent
/// (`Err`) from one that answered without a version (`Ok(None)`).
pub(crate) async fn probe_version_within(
    resolution: &Resolution,
    limit: std::time::Duration,
) -> Result<Option<String>, tokio::time::error::Elapsed> {
    let (program, argv): (PathBuf, Vec<std::ffi::OsString>) = match resolution {
        Resolution::Executable(path) => (path.clone(), Vec::new()),
        Resolution::NodeScript { node, script } => {
            (node.clone(), vec![script.as_os_str().to_os_string()])
        }
        Resolution::Unavailable => return Ok(None),
    };
    let mut command = openremote_harness::paths::app_command(&program);
    command
        .args(&argv)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    // Windows: no console flash, no Ctrl-C from a shared console; the
    // why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let probe = command.output();
    let output = tokio::time::timeout(limit, probe).await?;
    Ok(output
        .ok()
        .and_then(|output| parse_version(&String::from_utf8_lossy(&output.stdout))))
}

/// Grok has no status command. A browser login writes `~/.grok/auth.json`.
/// An xAI API key (`XAI_API_KEY`, or a model's `env_key`) is the other way
/// in, and it is enough on its own. A fixture binary is not Grok, so it
/// stays unknown.
pub(crate) fn probe_grok_signed_in(version: Option<&str>) -> Option<bool> {
    if !version?.starts_with("1.") {
        return None;
    }
    openremote_grok::auth::signed_in()
}

pub(crate) fn probe_pi_signed_in(resolution: &Resolution, fixture: bool) -> Option<bool> {
    if fixture || !resolution.is_available() {
        return None;
    }
    openremote_pi::config::auth_signed_in()
}

/// OpenCode v2 reports credentials via `opencode auth list --format json`;
/// v1 reported `N credentials` on `opencode providers list`.
pub(crate) async fn probe_opencode_signed_in(resolution: &Resolution) -> Option<bool> {
    if !resolution.is_available() {
        return None;
    }
    if let Some(words) = probe_words(resolution, &["auth", "list", "--format", "json"]).await {
        if let Some(signed) = parse_opencode_auth_list_json(&words) {
            return Some(signed);
        }
    }
    probe_signed_in(resolution, &["providers", "list"]).await
}

fn parse_opencode_auth_list_json(text: &str) -> Option<bool> {
    let from = text.find('[')?;
    let entries: Vec<Value> = serde_json::Deserializer::from_str(&text[from..])
        .into_iter()
        .next()?
        .ok()?;
    Some(entries.iter().any(|entry| {
        entry
            .get("connections")
            .and_then(Value::as_array)
            .is_some_and(|connections| !connections.is_empty())
    }))
}

/// Whether the CLI reports itself signed in, in its own words.
///
/// - Claude: `auth status` JSON `loggedIn`.
/// - Codex: `login status` prints "Logged in" or "Not logged in".
/// - OpenCode: `providers list` ends with "N credentials".
///
/// `None` when the command cannot be asked (fixture binaries, a CLI that
/// did not answer). A fixture must not be reported as signed out.
pub(crate) async fn probe_signed_in(resolution: &Resolution, args: &[&str]) -> Option<bool> {
    parse_signed_in(&probe_words(resolution, args).await?)
}

/// Remember a Codex that the system would not start.
fn note_refused_codex(resolution: &Resolution, err: &std::io::Error) {
    if let (std::io::ErrorKind::PermissionDenied, Resolution::Executable(path)) =
        (err.kind(), resolution)
    {
        openremote_codex::cannot_start(path);
    }
}

/// The version of a Codex that is not in use. Asking also shows whether it
/// can start.
pub(crate) async fn probe_codex_version(
    resolution: &Resolution,
    limit: std::time::Duration,
) -> Option<String> {
    match probe_output(resolution, &["--version"], limit).await {
        Ok(output) => {
            if let Resolution::Executable(path) = resolution {
                openremote_codex::can_start(path);
            }
            parse_version(&String::from_utf8_lossy(&output.stdout))
        }
        Err(err) => {
            note_refused_codex(resolution, &err);
            None
        }
    }
}

/// `None` when Codex did not answer, which is not a no. Neither is a run that
/// failed: an old Codex prints its help as well as a new one.
pub(crate) async fn probe_codex_device_login(
    resolution: &Resolution,
    fixture: bool,
    limit: std::time::Duration,
) -> Option<bool> {
    if fixture {
        return Some(false);
    }
    let silence = match probe_output(resolution, &["login", "--help"], limit).await {
        Ok(output) if output.status.success() => {
            let help = both_streams(&output);
            return Some(help.split_whitespace().any(|word| word == "--device-auth"));
        }
        Ok(output) => format!("it ended with {}", output.status),
        Err(err) => {
            note_refused_codex(resolution, &err);
            err.to_string()
        }
    };
    eprintln!(
        "openremote-daemon: Codex did not say whether it can have accounts: {silence} ({})",
        app_checks::program(resolution)
    );
    None
}

async fn probe_words(resolution: &Resolution, args: &[&str]) -> Option<String> {
    let limit = std::time::Duration::from_secs(8);
    let output = probe_output(resolution, args, limit).await.ok()?;
    Some(both_streams(&output))
}

fn both_streams(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// One bounded run of the CLI. No answer in time is an error as well.
async fn probe_output(
    resolution: &Resolution,
    args: &[&str],
    limit: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    let (program, mut argv): (PathBuf, Vec<std::ffi::OsString>) = match resolution {
        Resolution::Executable(path) => (path.clone(), Vec::new()),
        Resolution::NodeScript { node, script } => {
            (node.clone(), vec![script.as_os_str().to_os_string()])
        }
        Resolution::Unavailable => return Err(std::io::ErrorKind::NotFound.into()),
    };
    argv.extend(args.iter().map(|arg| (*arg).into()));
    let mut command = openremote_harness::paths::app_command(&program);
    command
        .args(&argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    // Windows: no console flash, no Ctrl-C from a shared console; the
    // why lives on openremote_harness::creation_flags.
    #[cfg(windows)]
    command.creation_flags(openremote_harness::creation_flags());
    let probe = command.output();
    match tokio::time::timeout(limit, probe).await {
        Ok(output) => output,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("no answer in {} seconds", limit.as_secs()),
        )),
    }
}

/// The harness's own status words. Anything else - a fixture's usage
/// text, a command the binary does not have - is unknown, not signed out.
fn permission_modes(id: &str) -> &'static [PermissionWord] {
    match id {
        "claude" | "codex" => CANONICAL_MODES_WITH_AUTO.as_slice(),
        "grok" | "agy" => MODES_THAT_CANNOT_ASK.as_slice(),
        "opencode" => CANONICAL_MODES_BASE.as_slice(),
        "muse" => MUSE_MODES.as_slice(),
        _ => &[],
    }
}

/// Whether a built-in App's driver takes `word` as it is although the App's
/// listed modes do not name it: the App's own spelling of a mode (Claude
/// Code's `acceptEdits`, Codex's `on-request`), kept so chats and scripts
/// that already use those words go on working, and OpenCode's permission
/// config object.
pub(crate) fn takes_native_permission(id: &str, word: &str) -> bool {
    match id {
        "claude" | "grok" => matches!(
            word,
            "default" | "acceptEdits" | "bypassPermissions" | "dontAsk"
        ),
        "codex" => matches!(word, "untrusted" | "on-failure" | "on-request" | "never"),
        "opencode" => openremote_opencode::driver::takes_permission(word),
        // Antigravity passes any other word to its own `--mode`.
        "agy" => true,
        _ => false,
    }
}

fn parse_signed_in(text: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    // The answer, with whatever the CLI warned about on stderr around it.
    let said = text.match_indices('{').find_map(|(at, _)| {
        serde_json::Deserializer::from_str(&text[at..])
            .into_iter::<Value>()
            .next()?
            .ok()?
            .get("loggedIn")?
            .as_bool()
    });
    if said.is_some() {
        return said;
    }
    if lower.contains("not logged in") {
        return Some(false);
    }
    if lower.contains("logged in") {
        return Some(true);
    }
    // OpenCode: "8 credentials" / "0 credentials". The box-drawing list
    // is not the fact; the count line is.
    if let Some(rest) = lower.split("credentials").next() {
        if lower.contains("credentials") {
            let count = rest
                .split(|c: char| !c.is_ascii_digit())
                .rfind(|p| !p.is_empty())
                .and_then(|p| p.parse::<u64>().ok());
            if let Some(count) = count {
                return Some(count > 0);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_come_out_of_whatever_the_cli_prints() {
        assert_eq!(
            parse_version("2.1.287 (Claude Code)"),
            Some("2.1.287".to_string())
        );
        assert_eq!(
            parse_version("codex-cli 0.160.0"),
            Some("0.160.0".to_string())
        );
        assert_eq!(
            parse_version("opencode v0.14.105\n"),
            Some("0.14.105".to_string())
        );
        assert_eq!(
            parse_version("muse 1.5.5-R11585.1"),
            Some("1.5.5".to_string())
        );
        assert_eq!(parse_version("no digits here"), None);
        assert_eq!(parse_version("1.2"), None);
        // a pre-release suffix never corrupts the number
        assert_eq!(parse_version("2.1.205-beta.1"), Some("2.1.205".to_string()));
    }

    #[test]
    fn opencode_v2_auth_list_json_reports_stored_credentials() {
        assert_eq!(parse_opencode_auth_list_json("[]"), Some(false));
        assert_eq!(
            parse_opencode_auth_list_json(r#"[{"id":"openai","connections":[]}]"#),
            Some(false)
        );
        assert_eq!(
            parse_opencode_auth_list_json(
                r#"[{"id":"openai","connections":[{"id":"cred_1","method":"oauth"}]}]"#
            ),
            Some(true)
        );
        assert_eq!(parse_opencode_auth_list_json("not json"), None);
    }

    #[test]
    fn sign_in_uses_the_harnesss_own_words() {
        assert_eq!(parse_signed_in(r#"{"loggedIn": true}"#), Some(true));
        assert_eq!(parse_signed_in(r#"{"loggedIn": false}"#), Some(false));
        assert_eq!(
            parse_signed_in("{\n  \"loggedIn\": false\n}\nWarning: {odd} settings ignored\n"),
            Some(false),
            "a warning beside the answer does not hide it"
        );
        assert_eq!(parse_signed_in("Logged in using ChatGPT"), Some(true));
        assert_eq!(parse_signed_in("Not logged in\n"), Some(false));
        assert_eq!(parse_signed_in("└  8 credentials\n"), Some(true));
        assert_eq!(parse_signed_in("0 credentials"), Some(false));
        // A fixture's usage text is not a sign-in fact.
        assert_eq!(parse_signed_in("fixture-agent 9.9.9\nUsage: fixture"), None);
    }

    #[test]
    fn fast_mode_gates_on_each_harnesss_own_minimum() {
        // claude: headless fastMode needs 2.1.205+
        assert!(fast_supported("claude", Some("2.1.205")));
        assert!(fast_supported("claude", Some("2.1.287")));
        assert!(!fast_supported("claude", Some("2.1.204")));
        assert!(!fast_supported("claude", None));
        assert!(prompt_suggestions_supported("claude", Some("2.1.357")));
        assert!(!prompt_suggestions_supported("claude", Some("2.1.356")));
        assert!(!prompt_suggestions_supported("claude", None));
        assert!(!prompt_suggestions_supported("codex", Some("9.9.9")));
        // codex: the fast service tier needs 0.110.0+
        assert!(fast_supported("codex", Some("0.110.0")));
        assert!(fast_supported("codex", Some("0.160.0")));
        assert!(!fast_supported("codex", Some("0.109.9")));
        // nobody else offers a fast mode
        assert!(!fast_supported("grok", Some("9.9.9")));
        assert!(!fast_supported("pi", Some("9.9.9")));
        assert!(!fast_supported("opencode", Some("9.9.9")));
        assert!(!fast_supported("agy", Some("9.9.9")));
    }

    #[test]
    fn permission_words_use_canonical_modes_with_auto_where_supported() {
        let with_auto = openremote_core::model::canonical_permission_modes(true);
        let without_auto = openremote_core::model::canonical_permission_modes(false);

        for id in ["claude", "codex"] {
            assert_eq!(
                permission_modes(id),
                with_auto.as_slice(),
                "{id} exposes the four base modes plus Auto"
            );
        }
        // Grok and Antigravity have the same modes and no way to ask: their
        // picker never promises a question that cannot come.
        for id in ["grok", "agy"] {
            let modes = permission_modes(id);
            assert!(
                modes
                    .iter()
                    .map(|m| &m.word)
                    .eq(with_auto.iter().map(|m| &m.word)),
                "{id}: {modes:?}"
            );
            let manual = modes[0].description.as_deref().unwrap_or_default();
            assert!(manual.contains("can't ask"), "{id}: {manual}");
        }
        assert_eq!(default_permission("claude"), Some("manual"));
        assert_eq!(default_permission("codex"), Some("accept_edits"));
        assert_eq!(default_permission("grok"), Some("manual"));
        assert_eq!(default_permission("agy"), Some("manual"));

        assert_eq!(
            permission_modes("opencode"),
            without_auto.as_slice(),
            "opencode exposes the four base modes without AI-reviewed Auto"
        );
        assert_eq!(default_permission("opencode"), Some("manual"));

        let muse: Vec<_> = permission_modes("muse").iter().collect();
        assert_eq!(
            muse.iter().map(|m| m.word.as_str()).collect::<Vec<_>>(),
            ["manual", "plan", "auto", "bypass_permissions"]
        );
        assert_eq!(
            muse[0].description.as_deref(),
            Some("Asks before commands. Muse edits project files without asking.")
        );

        // Pi has no interactive permission prompt system.
        assert_eq!(permission_modes("pi").len(), 0, "pi has no words");
        assert_eq!(default_permission("pi"), None);

        // Every default must be one of its own advertised modes.
        for id in ["claude", "codex", "grok", "agy", "opencode", "muse"] {
            let default = default_permission(id).expect("words but no default");
            assert!(
                permission_modes(id).iter().any(|w| w.word == default),
                "{id}'s default {default} is not one of its words"
            );
        }
    }

    #[test]
    fn each_harness_advertises_what_its_driver_honors() {
        let honors = |id: &str, version: Option<&str>| {
            harness_from(id, id, &Resolution::Unavailable, version).honors
        };
        let claude = honors("claude", Some("2.1.287"));
        assert!(
            claude.effort && claude.mcp && claude.plugins && claude.tools && claude.fast,
            "claude honors effort, fast, mcp, plugins and tools: {claude:?}"
        );
        assert!(claude.attachments, "claude reads pictures: {claude:?}");
        let codex = honors("codex", Some("0.160.0"));
        assert!(codex.effort && codex.mcp && codex.fast && codex.tools && codex.attachments);
        assert!(!codex.plugins);
        let grok = honors("grok", None);
        assert!(grok.effort && grok.attachments);
        assert!(!grok.fast && !grok.mcp && !grok.plugins && !grok.tools);
        let pi = honors("pi", Some("1.4.0"));
        assert!(pi.effort && pi.mcp && !pi.plugins && !pi.tools);
        assert!(!honors("pi", Some("0.98.0")).mcp);
        assert!(
            pi.attachments,
            "pi reads pictures on its rpc prompt: {pi:?}"
        );
        let opencode = honors("opencode", None);
        assert!(
            opencode.effort
                && opencode.mcp
                && !opencode.fast
                && !opencode.plugins
                && !opencode.tools
                && !opencode.attachments,
            "opencode honors effort and mcp and gates attachments on v2+: {opencode:?}"
        );
        let agy = honors("agy", None);
        assert!(
            agy.attachments && !agy.effort && !agy.fast && !agy.mcp && !agy.plugins && !agy.tools,
            "agy honors attachments and no unsupported flags: {agy:?}"
        );
        let muse = honors("muse", None);
        assert!(muse.effort && muse.mcp && muse.tools && muse.attachments);
        assert!(!muse.fast && !muse.plugins);
        assert!(honors("opencode", Some("2.0.0")).attachments);
        assert!(honors("opencode", Some("2.0.0")).mcp);
        assert!(!honors("opencode", Some("1.16.0")).attachments);
        assert!(honors("opencode", Some("1.16.0")).mcp);
        // Fast is the version's fact on the two harnesses that have it.
        assert!(!honors("claude", Some("2.1.204")).fast);
        assert!(!honors("codex", Some("0.109.9")).fast);
    }

    #[test]
    fn a_plugin_harness_advertises_only_the_effort_its_manifest_models_name() {
        let mut spec = HarnessSpec {
            id: "toy".into(),
            name: "Toy".into(),
            plugin: "toy@local".into(),
            dir: std::path::PathBuf::new(),
            driver: std::path::PathBuf::new(),
            args: Vec::new(),
            models: Some(vec![ModelDescriptor {
                model: "toy-1".into(),
                display_name: None,
                resolved_model: None,
                reasoning_efforts: vec!["high".into()],
                is_default: true,
                detail: None,
                note: None,
            }]),
            default_model: Some("toy-1".into()),
            models_captured_at: None,
            settings_live: false,
            traits: crate::plugins::HarnessTraits::default(),
            enabled: true,
            icon: None,
            problem: None,
        };
        let row = plugin_honors(&spec);
        assert!(row.effort, "a manifest with effort tiers honors the pick");
        assert!(!row.fast && !row.mcp && !row.plugins && !row.tools && !row.attachments);
        // No catalog means no effort picker, so the row must not claim one.
        spec.models = None;
        assert!(!plugin_honors(&spec).effort);
        // A manifest that says `fast` and `mcp` honors exactly those two.
        spec.traits.fast = true;
        spec.traits.mcp = true;
        let row = plugin_honors(&spec);
        assert!(row.fast && row.mcp);
        assert!(!row.effort && !row.plugins && !row.tools && !row.attachments);
        // A manifest that says `attachments` gets the composer's attach
        // button, and nothing else changes.
        spec.traits.attachments = true;
        let row = plugin_honors(&spec);
        assert!(row.attachments && row.fast && row.mcp);
        assert!(!row.effort && !row.plugins && !row.tools);
    }

    #[test]
    fn native_acp_apps_register_once_and_keep_existing_presets() {
        let exe = std::env::current_exe().unwrap();
        let apps = openremote_acp::apps::APPS;
        let overrides = apps
            .iter()
            .map(|app| (app.id.to_owned(), exe.clone()))
            .collect();
        let mut saved = openremote_acp::find_preset("copilot").unwrap();
        saved.env.insert("EXAMPLE".into(), "saved".into());
        let found = Found::look(&overrides, &[], &[saved.clone()], None);
        let registry = HarnessRegistry::build(&found, &Checks::default());
        let rows = registry.harnesses();
        for app in apps {
            assert_eq!(rows.iter().filter(|row| row.id == app.id).count(), 1);
            let row = rows.iter().find(|row| row.id == app.id).unwrap();
            assert!(row.available && row.settings_live && row.plugin.is_none());
            assert_eq!(row.honors.mcp, app.id != "devin");
            let Some(Backend::Acp(backend)) = registry.backend(app.id) else {
                panic!("missing {}", app.id);
            };
            assert!(backend.config.is_known_app());
            assert_eq!(backend.config.args, app.args);
            if app.id == "copilot" {
                assert_eq!(backend.config.env, saved.env);
            }
        }
    }

    #[tokio::test]
    async fn acp_entries_register_honestly_and_never_shadow_builtins() {
        let exe = std::path::PathBuf::from(env!("CARGO"));
        let missing = std::env::temp_dir().join("or-acp-registry-test-absent");
        let mut overrides = HashMap::new();
        // Override all built-ins so the test never probes real machine CLIs.
        for id in ["codex", "grok", "pi", "opencode", "agy", "muse"] {
            overrides.insert(id.to_string(), missing.clone());
        }
        overrides.insert("claude".to_string(), exe.clone());
        overrides.insert("custom-acp".to_string(), exe.clone());

        let temp = tempfile::tempdir().expect("tempdir");
        assert!(load_acp_harnesses(temp.path()).unwrap().is_empty());

        let configs = vec![
            openremote_acp::AcpHarnessConfig {
                id: "custom-acp".to_string(),
                label: "Custom ACP".to_string(),
                command: "custom-acp-cli".to_string(),
                args: vec!["--acp".to_string()],
                env: std::collections::BTreeMap::new(),
                icon: Some("terminal".to_string()),
            },
            // Reserved built-in id must be marked unavailable without shadowing.
            openremote_acp::AcpHarnessConfig {
                id: "claude".to_string(),
                label: "Impostor Claude".to_string(),
                command: exe.to_string_lossy().into_owned(),
                args: Vec::new(),
                env: std::collections::BTreeMap::new(),
                icon: None,
            },
            // Duplicate ACP id must not overwrite the first registration.
            openremote_acp::AcpHarnessConfig {
                id: "custom-acp".to_string(),
                label: "Duplicate ACP".to_string(),
                command: exe.to_string_lossy().into_owned(),
                args: Vec::new(),
                env: std::collections::BTreeMap::new(),
                icon: None,
            },
        ];
        let registry = HarnessRegistry::probe_with_acp(&overrides, &[], &configs).await;
        assert!(matches!(
            registry.backend("custom-acp"),
            Some(Backend::Acp(acp)) if acp.config.label == "Custom ACP"
        ));
        assert!(matches!(
            registry.backend("claude"),
            Some(Backend::Claude(_))
        ));
        let rows = registry.harnesses();
        let valid_row = rows
            .iter()
            .find(|h| h.id == "custom-acp" && h.name == "Custom ACP")
            .expect("custom-acp row");
        assert!(valid_row.available);
        assert!(valid_row.honors.mcp);
        assert!(!valid_row.honors.fast && !valid_row.honors.attachments);

        let impostor = rows
            .iter()
            .find(|h| h.id == "claude" && h.name == "Impostor Claude")
            .expect("impostor row");
        assert!(!impostor.available);
        assert!(impostor.problem.is_some());

        let dup = rows
            .iter()
            .find(|h| h.id == "custom-acp" && h.name == "Duplicate ACP")
            .expect("duplicate row");
        assert!(!dup.available);
        assert!(dup.problem.is_some());
    }

    /// Until an App has its own account support, a chat on an added account
    /// stops before any program starts.
    #[tokio::test]
    async fn a_driver_without_account_support_refuses_one_before_it_starts() {
        let mut config = crate::kilo::config();
        config.command = "my-agent".into();
        let backend = Backend::Acp(Box::new(AcpBackend {
            config,
            resolution: Resolution::Unavailable,
        }));
        let opts = SpawnOptions {
            account: Some(openremote_harness::AccountLaunch::default()),
            ..Default::default()
        };
        let Err(refusal) = backend.spawn(opts).await else {
            panic!("an account was ignored");
        };
        assert!(
            refusal.to_string().contains("can't use added accounts yet"),
            "{refusal}"
        );
    }

    /// A chat that moves takes its conversation along inside its account's
    /// folder, never from or to the person's own.
    #[test]
    fn a_claude_conversation_follows_its_chat_in_the_accounts_folder() {
        let dir = tempfile::tempdir().unwrap();
        let [home, other, folder] = ["home", "other", "work"].map(|name| dir.path().join(name));
        let old = home.join("projects").join("-old");
        for made in [&old, &other, &folder] {
            std::fs::create_dir_all(made).unwrap();
        }
        let chat = "0b5f2c1e-1111-2222-3333-444455556666";
        std::fs::write(old.join(format!("{chat}.jsonl")), "{}\n").unwrap();
        let claude = Backend::Claude(Resolution::Unavailable);
        assert!(!claude.follow_conversation(chat, &folder, Some(&other)));
        assert!(claude.follow_conversation(chat, &folder, Some(&home)));
        let found = openremote_claude::conversations::find(&home, chat, Some(&folder));
        assert!(found.is_some_and(|file| !file.starts_with(&old)));
        // Another App has nothing to say of an account's default model.
        let pi = Backend::Pi(Resolution::Unavailable);
        assert_eq!(pi.default_model(Some(&home)), None);
    }

    #[test]
    fn an_acp_app_the_person_added_has_no_accounts_under_any_id() {
        let app = apps::adapter(crate::app_accounts::apps::fixture::KEY).unwrap();
        let answer = |command: &str| {
            let mut registry = HarnessRegistry::found(app.id(), None);
            let mut config = crate::kilo::config();
            config.command = command.into();
            registry.entries[0].backend = Some(Backend::Acp(Box::new(AcpBackend {
                config,
                resolution: Resolution::Unavailable,
            })));
            let registry = registry.offered_for_test();
            let described = registry.harnesses().remove(0).app_accounts.is_some();
            (described, registry.may_have_accounts(app.as_ref()).is_ok())
        };
        assert_eq!(answer("kilo"), (true, true));
        assert_eq!(answer("my-agent"), (false, false));
    }

    #[test]
    fn a_plugins_row_has_the_accounts_its_manifest_declares() {
        use crate::plugins::{HarnessTraits, PluginAccounts, PluginSignIn};

        // Also under an ID that RMA knows: the manifest is what counts.
        for id in ["toy", "grok"] {
            for declared in [true, false] {
                let command = |word: &str| vec![word.to_owned()];
                let accounts = declared.then(|| PluginAccounts {
                    home_env: "TOY_HOME".into(),
                    remove_env: Vec::new(),
                    login: command("login"),
                    status: command("status"),
                    logout: command("logout"),
                    sign_in: PluginSignIn::Paste,
                    identity: false,
                });
                let mut registry = HarnessRegistry::found(id, Some("1.0.0"));
                let entry = &mut registry.entries[0];
                entry.harness.plugin = Some("toy@local".into());
                entry.backend = Some(Backend::Plugin(Box::new(PluginBackend {
                    spec: HarnessSpec {
                        id: id.into(),
                        name: "Toy".into(),
                        plugin: "toy@local".into(),
                        dir: PathBuf::new(),
                        driver: PathBuf::new(),
                        args: Vec::new(),
                        models: None,
                        default_model: None,
                        models_captured_at: None,
                        settings_live: false,
                        traits: HarnessTraits {
                            accounts,
                            ..HarnessTraits::default()
                        },
                        enabled: true,
                        icon: None,
                        problem: None,
                    },
                })));
                let mut registry = registry.offered_for_test();
                assert_eq!(registry.account_app(id).is_some(), declared);
                let known = registry.plugin_account_apps().len();
                assert_eq!(known, usize::from(declared));
                let row = registry.harnesses().remove(0).app_accounts;
                assert_eq!(row.is_some(), declared);
                if let Some(row) = row {
                    assert!(row.supported && !row.identity_checked);
                    let said = serde_json::to_value(row).unwrap();
                    assert_eq!(said["sign_in"], "paste");
                }
                registry.mark_unavailable(id);
                assert!(registry.account_app(id).is_none());
            }
        }
    }

    #[test]
    fn only_a_known_no_takes_codex_accounts_away() {
        // Whether it takes accounts, as far as it said, and whether it was asked.
        let row = |takes: Option<bool>, asked: bool| {
            let mut registry = HarnessRegistry::found("codex", None);
            registry.entries[0].harness.app_accounts_supported = takes == Some(true);
            registry.accounts_unknown = takes.is_none();
            registry.codex_asked = asked;
            let registry = registry.offered_for_test();
            let app = apps::adapter("codex").unwrap();
            let allowed = registry.may_have_accounts(app.as_ref()).is_ok();
            let told = registry.harnesses().remove(0).app_accounts.unwrap();
            (serde_json::to_value(told).unwrap(), allowed)
        };
        let (pending, _) = row(None, false);
        assert_eq!(pending["supported"], false);
        assert_eq!(pending["check"], "pending");
        let (silent, allowed) = row(None, true);
        assert_eq!(silent["supported"], true);
        assert_eq!(silent["check"], "unanswered");
        assert!(allowed);
        let (yes, allowed) = row(Some(true), true);
        assert_eq!(yes["supported"], true);
        assert!(yes.get("check").is_none() && allowed);
        let (no, allowed) = row(Some(false), true);
        assert_eq!(no["supported"], false);
        assert_eq!(no["reason"], "Update Codex to add accounts.");
        assert!(no.get("check").is_none() && !allowed);
    }

    #[tokio::test]
    async fn a_codex_that_cannot_start_has_not_said_no() {
        let limit = std::time::Duration::from_secs(30);
        let ask = async |program: PathBuf| {
            probe_codex_device_login(&Resolution::Executable(program), false, limit).await
        };
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ask(dir.path().join("codex")).await, None);
        // This test program prints a help without the flag.
        assert_eq!(ask(std::env::current_exe().unwrap()).await, Some(false));
    }

    #[test]
    fn a_row_says_what_accounts_the_app_can_have() {
        use crate::app_accounts::apps::fixture;
        use openremote_core::model::AccountSignIn;

        let row = |id: &str, version: &str| {
            let registry = HarnessRegistry::found(id, Some(version)).offered_for_test();
            let answer = apps::adapter(id).map(|app| registry.may_have_accounts(app.as_ref()));
            (registry.harnesses().remove(0), answer)
        };
        let (key, answer) = row(fixture::KEY, "2.0.0");
        assert_eq!(answer, Some(Ok(())));
        assert!(!key.app_accounts_supported, "older consoles read this one");
        let accounts = key.app_accounts.unwrap();
        assert!(accounts.supported && !accounts.identity_checked);
        assert_eq!(accounts.sign_in, AccountSignIn::Key);
        assert_eq!(accounts.key.unwrap().label, "Fixture key");

        let (old, answer) = row(fixture::IN_PLACE, "1.0.0");
        let accounts = serde_json::to_value(old.app_accounts.unwrap()).unwrap();
        assert_eq!(accounts["supported"], false);
        assert_eq!(accounts["reason"], "Update Fixture to 2 or later.");
        assert_eq!(accounts["sign_in"], "paste");
        assert!(accounts["caution"].is_null() && accounts.get("preview").is_none());
        assert!(accounts["key"].is_null());
        assert!(answer.unwrap().unwrap_err().starts_with("Update Fixture"));

        let warned = row(fixture::ASKED, "2.0.0").0.app_accounts.unwrap();
        assert!(warned.supported);
        assert_eq!(
            warned.caution.as_deref(),
            Some("This may sign you out elsewhere.")
        );
        assert!(row("no-accounts", "2.0.0").0.app_accounts.is_none());
        let claude = row("claude", "2.1.326").0.app_accounts.unwrap();
        assert!(claude.supported && claude.identity_checked && claude.usage);
        assert_eq!(claude.sign_in, AccountSignIn::Paste);
        let old = row("claude", "2.1.325").0.app_accounts.unwrap();
        assert!(old.reason.unwrap().contains("Update Claude Code"));
        let grok = row("grok", "2.0.0").0.app_accounts.unwrap();
        assert!(grok.supported && grok.usage && grok.identity_checked);
        assert_eq!(grok.sign_in, AccountSignIn::OwnPage);

        assert!(row("pi", "0.99.0").0.app_accounts.unwrap().supported);
        let pi = row("pi", "0.98.9").0.app_accounts.unwrap();
        assert!(pi.reason.unwrap().contains("Update Pi Agent"));

        assert!(row("opencode", "2.0.20").0.app_accounts.unwrap().supported);
        let old = row("opencode", "1.4.0").0.app_accounts.unwrap();
        assert!(old.reason.unwrap().contains("Update OpenCode"));

        let agy = row("agy", "1.6.0").0.app_accounts.unwrap();
        assert!(agy.supported && agy.sign_in == AccountSignIn::Paste);
        assert!(agy.caution.unwrap().contains("sign you out"));
        let old = row("agy", "1.5.32").0.app_accounts.unwrap();
        assert!(old.reason.unwrap().contains("Update Antigravity"));

        // Codex answers for itself, not by its version.
        let (codex, answer) = row("codex", "9.9.9");
        assert!(!codex.app_accounts.unwrap().supported);
        assert!(answer.unwrap().unwrap_err().contains("Update Codex"));
    }
}
