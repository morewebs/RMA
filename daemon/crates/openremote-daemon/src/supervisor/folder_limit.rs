//! A bot that may change files only in its folder: whether a chat has the
//! limit, and what its App is started with. Everything here fails closed. A
//! chat whose limit can't be read or applied does not run, and says why.

use std::path::{Path, PathBuf};

use openremote_bots::{BotError, BotStore};
use openremote_harness::{FolderLimit, SpawnOptions};

use super::*;

/// The one argument that leaves RMA's MCP server with the bot's own tools.
/// The others act outside the folder: the browser, workers and plugins.
pub(crate) const BOT_TOOLS_ONLY: &str = "--bot-tools-only";

/// `path` as the system resolves it, as far as it exists.
fn whole(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Why a bot can't be kept to `folder`: writing there would undo the limit.
/// `settings` are the folders Codex reads its own settings from.
fn unfit(folder: &Path, data: &Path, home: &Path, settings: &[PathBuf]) -> Option<&'static str> {
    let (folder, data) = (whole(folder), whole(data));
    if data.starts_with(&folder) {
        return Some("that folder holds RMA's own files");
    }
    if let Ok(inner) = folder.strip_prefix(&data) {
        let parts: Vec<_> = inner.iter().filter_map(|part| part.to_str()).collect();
        // A bot's workspace, and a chat's own copy of a project.
        let own = matches!(parts.as_slice(), ["bots", _, "workspace", ..])
            || matches!(parts.as_slice(), ["chat-worktrees" | "worktrees", _, ..]);
        if !own {
            return Some("that folder holds RMA's own files");
        }
    }
    if whole(home).starts_with(&folder) {
        return Some("that folder holds your home folder");
    }
    let holds = |settings: &PathBuf| {
        let settings = whole(settings);
        settings.starts_with(&folder) || folder.starts_with(&settings)
    };
    settings
        .iter()
        .any(holds)
        .then_some("that folder holds Codex's settings")
}

impl Supervisor {
    fn limit_place(&self, id: &SessionId) -> PathBuf {
        self.with_store(|s| s.dir().join("folder-limit").join(id.to_string()))
    }

    /// Whether a bot of this chat is kept to its folder, as its file says now.
    /// In a group, one such bot limits the chat.
    fn bot_is_limited(&self, session: &Session) -> Result<bool, SupervisorError> {
        let store = BotStore::new(self.with_store(|s| s.dir().to_path_buf()));
        for bot in session.bot_id.iter().chain(&session.participant_bot_ids) {
            match store.get_bot(bot) {
                Ok(config) if config.isolated_computer => return Ok(true),
                Ok(_) => {}
                // Another computer's bot, or one that is gone. A chat that ran
                // with the limit here does not go on without it.
                Err(BotError::NotFound(_)) if !self.limit_place(&session.id).exists() => {}
                Err(_) => {
                    return Err(SupervisorError::Conflict(
                        "RMA couldn't read whether this bot is limited to its folder, so it didn't start.".into(),
                    ));
                }
            }
        }
        Ok(false)
    }

    /// Whether the chat runs with the limit. An error is why it can't run.
    pub(super) fn folder_limited(&self, session: &Session) -> Result<bool, SupervisorError> {
        if !self.bot_is_limited(session)? {
            return Ok(false);
        }
        if session.harness != "codex" {
            let apps = self.harnesses();
            let app = apps.iter().find(|app| app.id == session.harness);
            let name = app.map_or(session.harness.as_str(), |app| app.name.as_str());
            return Err(SupervisorError::Conflict(format!(
                "This bot is limited to its folder, and {name} can't do that. Choose Codex for it, or turn the limit off."
            )));
        }
        Ok(true)
    }

    /// Puts the chat's limit on what its App is started with: the last step
    /// before every start.
    pub(super) fn limit_to_folder(
        &self,
        session: &Session,
        mut opts: SpawnOptions,
    ) -> Result<SpawnOptions, SupervisorError> {
        let place = self.limit_place(&session.id);
        if !self.folder_limited(session)? {
            // A bot deleted later is then not taken for a limited one.
            let _ = std::fs::remove_dir_all(&place);
            return Ok(opts);
        }
        let refuse = |why: &str| {
            Err(SupervisorError::Conflict(format!(
                "This bot can't be kept to its folder: {why}. Choose another folder for it, or turn the limit off."
            )))
        };
        let Some(folder) = &session.workspace else {
            return refuse("this conversation has no folder of its own");
        };
        let data = self.with_store(|s| s.dir().to_path_buf());
        let home = Self::home_dir();
        let mut settings = vec![home.join(".codex")];
        settings.extend(std::env::var_os("CODEX_HOME").map(PathBuf::from));
        settings.extend(opts.account_home().map(Path::to_path_buf));
        if let Some(why) = unfit(folder, &data, &home, &settings) {
            return refuse(why);
        }
        let tmp = place.join("tmp");
        if openremote_core::fsx::create_private_dir(&place)
            .and_then(|()| openremote_core::fsx::create_private_dir(&tmp))
            .is_err()
        {
            return Err(SupervisorError::Conflict(
                "RMA couldn't make the temporary folder a limited bot needs, so it didn't start."
                    .into(),
            ));
        }
        opts.mcp_servers.retain(|server| server.id == "openremote");
        for server in &mut opts.mcp_servers {
            server.args.push(BOT_TOOLS_ONLY.into());
        }
        opts.plugin_dirs.clear();
        opts.tool_hook = None;
        opts.folder_limit = Some(FolderLimit {
            tmp,
            unreadable: vec![data.join("token")],
        });
        Ok(opts)
    }
}

/// A start that failed, in the words the chat shows.
pub(super) fn start_failed(error: openremote_harness::DriverError) -> SupervisorError {
    match error {
        openremote_harness::DriverError::Limited(why) => SupervisorError::Conflict(why),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::HarnessRegistry;

    struct Place {
        dir: tempfile::TempDir,
        supervisor: Arc<Supervisor>,
        bots: BotStore,
    }

    fn place(app: &str) -> Place {
        let dir = tempfile::tempdir().unwrap();
        let store = openremote_core::Store::open(dir.path().to_path_buf()).unwrap();
        let supervisor = Supervisor::new(
            Arc::new(StdMutex::new(store)),
            HarnessRegistry::found(app, None),
        );
        let bots = BotStore::new(dir.path());
        Place {
            dir,
            supervisor,
            bots,
        }
    }

    impl Place {
        /// A bot with the limit on or off, and its workspace.
        fn bot(&self, id: &str, app: &str, limited: bool) -> PathBuf {
            let mut config = openremote_bots::BotConfig::new(id, id, id, app).unwrap();
            config.isolated_computer = limited;
            self.bots.create_bot(&config, "", "").unwrap().workspace_dir
        }

        fn chat(&self, bot: &str, app: &str, folder: Option<PathBuf>) -> Session {
            serde_json::from_value(serde_json::json!({
                "id": SessionId::new(), "harness": app, "workspace": folder,
                "status": "idle", "created_at": 1, "updated_at": 1, "next_turn": 0,
                "bot_id": bot, "permission_mode": "bypass_permissions",
            }))
            .unwrap()
        }

        fn started(&self, chat: &Session) -> Result<SpawnOptions, String> {
            let server = |id: &str| openremote_harness::McpServer {
                id: id.into(),
                command: "x".into(),
                args: vec![],
            };
            let opts = SpawnOptions {
                mcp_servers: vec![server("a-plugin"), server("openremote")],
                plugin_dirs: vec!["p".into()],
                tool_hook: Some(openremote_harness::ToolHook {
                    command: "h".into(),
                    args: vec![],
                }),
                ..Default::default()
            };
            self.supervisor
                .limit_to_folder(chat, opts)
                .map_err(|e| e.to_string())
        }
    }

    #[test]
    fn a_limited_bot_starts_with_the_limit_and_nothing_that_runs_outside_it() {
        let place = place("codex");
        let folder = place.bot("kept", "codex", true);
        let chat = place.chat("kept", "codex", Some(folder));
        let opts = place.started(&chat).unwrap();
        let limit = opts.folder_limit.expect("the limit");
        assert!(limit.tmp.is_dir());
        assert_eq!(limit.unreadable, [place.dir.path().join("token")]);
        assert_eq!(opts.mcp_servers.len(), 1);
        assert_eq!(opts.mcp_servers[0].id, "openremote");
        assert_eq!(opts.mcp_servers[0].args, [BOT_TOOLS_ONLY]);
        assert!(opts.plugin_dirs.is_empty() && opts.tool_hook.is_none());
    }

    #[test]
    fn a_bot_without_the_limit_starts_as_it_always_did() {
        let place = place("codex");
        let folder = place.bot("free", "codex", false);
        let opts = place
            .started(&place.chat("free", "codex", Some(folder)))
            .unwrap();
        assert!(opts.folder_limit.is_none() && opts.tool_hook.is_some());
        assert_eq!(opts.mcp_servers.len(), 2);
    }

    #[test]
    fn an_app_that_cant_hold_the_limit_is_refused_by_name() {
        for app in ["claude", "grok", "pi", "opencode", "agy"] {
            let place = place(app);
            let folder = place.bot("kept", app, true);
            let why = place
                .started(&place.chat("kept", app, Some(folder)))
                .unwrap_err();
            assert!(why.contains("can't do that. Choose Codex"), "{app}: {why}");
        }
    }

    #[test]
    fn a_group_is_limited_when_one_of_its_bots_is() {
        let place = place("codex");
        let folder = place.bot("free", "codex", false);
        place.bot("kept", "codex", true);
        let mut chat = place.chat("free", "codex", Some(folder));
        chat.participant_bot_ids = vec!["free".into(), "kept".into()];
        assert!(place.started(&chat).unwrap().folder_limit.is_some());
    }

    #[test]
    fn a_limit_that_cant_be_read_stops_the_bot() {
        let place = place("codex");
        let folder = place.bot("kept", "codex", true);
        let chat = place.chat("kept", "codex", Some(folder.clone()));
        let file = place.bots.bot_dir("kept").unwrap().join("bot.json");
        std::fs::write(&file, "{").unwrap();
        assert!(place.started(&chat).unwrap_err().contains("couldn't read"));
        // A chat that ran limited does not go on free once its bot is gone.
        place.bots.delete_bot("kept").unwrap();
        assert!(place.started(&chat).unwrap().folder_limit.is_none());
        std::fs::create_dir_all(place.supervisor.limit_place(&chat.id)).unwrap();
        assert!(place.started(&chat).is_err());
    }

    #[test]
    fn a_folder_that_would_undo_the_limit_is_refused() {
        let place = place("codex");
        place.bot("kept", "codex", true);
        let data = place.dir.path();
        let outer = data.parent().unwrap().to_path_buf();
        for folder in [
            None,
            Some(outer),
            Some(data.to_path_buf()),
            Some(data.join("bots").join("kept")),
            Some(Supervisor::home_dir()),
            Some(Supervisor::home_dir().join(".codex")),
        ] {
            let shown = format!("{folder:?}");
            let why = place
                .started(&place.chat("kept", "codex", folder))
                .unwrap_err();
            assert!(
                why.contains("can't be kept to its folder"),
                "{shown}: {why}"
            );
        }
        let project = tempfile::tempdir().unwrap();
        let chat = place.chat("kept", "codex", Some(project.path().to_path_buf()));
        assert!(place.started(&chat).is_ok());
    }

    /// Whatever path leads to a start, no App but Codex is handed the limit.
    #[tokio::test]
    async fn no_other_backend_starts_with_the_limit_on() {
        let opts = SpawnOptions {
            folder_limit: Some(FolderLimit {
                tmp: "t".into(),
                unreadable: vec![],
            }),
            ..Default::default()
        };
        for backend in [
            Backend::Claude(Resolution::Unavailable),
            Backend::Grok(Resolution::Unavailable),
            Backend::Pi(Resolution::Unavailable),
            Backend::Opencode(Resolution::Unavailable),
            Backend::Agy(Resolution::Unavailable),
        ] {
            let Err(refusal) = backend.spawn(opts.clone()).await else {
                panic!("a limit was ignored");
            };
            assert!(refusal.to_string().contains("limited to its folder"));
        }
    }
}
