use std::path::PathBuf;

use openremote_core::{MarketplaceRecord, MarketplaceSource, PluginScope, Store};
use serde_json::{Value, json};

use super::*;

/// A daemon whose official marketplace is a folder on this machine.
struct Setup {
    app: Arc<App>,
    data: tempfile::TempDir,
    market: tempfile::TempDir,
}

fn write(dir: &Path, path: &str, body: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn official_record(dir: &Path) -> MarketplaceRecord {
    MarketplaceRecord {
        name: OFFICIAL.into(),
        source: MarketplaceSource::Directory {
            path: dir.to_string_lossy().into_owned(),
        },
        enabled: true,
        removable: false,
        owner: None,
        description: None,
        plugin_count: 1,
        added_at: 1,
        refreshed_at: None,
        error: None,
        heads: Default::default(),
    }
}

impl Setup {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let market = tempfile::tempdir().unwrap();
        let store = Arc::new(StdMutex::new(
            Store::open(data.path().to_path_buf()).unwrap(),
        ));
        let supervisor = crate::supervisor::Supervisor::new(
            Arc::clone(&store),
            crate::registry::HarnessRegistry::none(),
        );
        let app = App::assemble(
            crate::app::AppOptions {
                data_dir: data.path().to_path_buf(),
                token: "test".into(),
                cloud: openremote_cloud::CloudConfig::from_env(),
            },
            store,
            supervisor,
        );
        let record = official_record(market.path());
        lock_recovering(&app.store)
            .put_marketplace(record.clone())
            .unwrap();
        app.plugin_updates.set_config(Config {
            official: record.source,
            ..Config::default()
        });
        Self { app, data, market }
    }

    /// The marketplace offers `toy` with these files.
    fn offer(&self, version: &str, manifest: Value, files: &[(&str, &str)]) {
        let plugin = self.market.path().join("toy");
        let _ = std::fs::remove_dir_all(&plugin);
        let mut own = json!({"api": 1, "name": "toy", "version": version, "runtime": "content"});
        for (key, value) in manifest.as_object().unwrap() {
            own[key] = value.clone();
        }
        write(&plugin, "openremote.json", &own.to_string());
        write(&plugin, "skills/greet/SKILL.md", &format!("# {version}"));
        for (path, body) in files {
            write(&plugin, path, body);
        }
        write(
            self.market.path(),
            ".claude-plugin/marketplace.json",
            &json!({"name": OFFICIAL, "plugins": [{"name": "toy", "source": "./toy"}]}).to_string(),
        );
    }

    async fn install(&self, scope: PluginScope, project: Option<openremote_core::ProjectId>) {
        let source = SourceRequest::Marketplace {
            marketplace: OFFICIAL.into(),
            plugin: "toy".into(),
            approve_command: None,
        };
        let Ok(crate::http::Resolved::Fetch(request)) =
            crate::http::resolve_stage(&self.app, source)
        else {
            panic!("the entry resolves");
        };
        let (stage, _, _) = self.app.plugins.stage(*request, Vec::new()).await.unwrap();
        let staged = self.app.plugins.take_staged(&stage).unwrap();
        crate::plugin_runtime::install::install(&self.app, staged, scope, project)
            .await
            .unwrap();
    }

    /// Version 1 installed for this machine, ready for an offer.
    async fn installed(manifest: Value, files: &[(&str, &str)]) -> Self {
        let setup = Self::new();
        setup.offer("1.0.0", manifest, files);
        setup.install(PluginScope::Machine, None).await;
        setup
    }

    fn record(&self) -> InstalledPlugin {
        lock_recovering(&self.app.store)
            .installed_plugin("toy@openremote")
            .unwrap()
            .clone()
    }

    fn version(&self) -> String {
        self.record().version.unwrap()
    }

    fn folder(&self) -> PathBuf {
        self.data.path().join("plugins/openremote/toy")
    }

    fn entry(&self) -> EntryView {
        let market = official(&self.app).expect("the official marketplace");
        let catalog =
            crate::marketplace::read_catalog(&self.app.marketplaces.catalog_dir(&market)).unwrap();
        let installed: Vec<InstalledPlugin> = lock_recovering(&self.app.store)
            .installed_plugins()
            .into_iter()
            .cloned()
            .collect();
        let mut entries = crate::marketplace::entry_views(
            &market,
            &catalog,
            self.app.marketplaces.files(&market).as_deref(),
            &installed,
            &[],
        );
        annotate(&self.app, &mut entries);
        entries.remove(0)
    }

    fn nothing_staged(&self) -> bool {
        std::fs::read_dir(self.data.path().join("plugins/.staging"))
            .map(|d| d.count() == 0)
            .unwrap_or(true)
    }
}

#[tokio::test]
async fn an_update_that_asks_for_nothing_new_installs_itself_and_keeps_what_was_here() {
    let harmless = json!({
        "runtime": "js",
        "powers": ["network"],
        "entry": "ui/page.html",
        "contributes": {"settings": [
            {"key": "address", "type": "string", "label": "Address", "default": "https://a.example/v1"},
            {"key": "api_key", "type": "secret", "label": "Key", "sendTo": "address"},
        ]},
    });
    let setup = Setup::installed(harmless.clone(), &[("ui/page.html", "1")]).await;
    let id = "toy@openremote";
    lock_recovering(&setup.app.store)
        .set_installed_plugin_enabled(id, false)
        .unwrap();
    let values = json!({"api_key": "s3cret"}).as_object().unwrap().clone();
    setup.app.plugin_runtime.settings.save(id, &values).unwrap();
    setup.offer("1.1.0", harmless, &[("ui/page.html", "2")]);
    // Before it has been looked at, it is not the user's to deal with.
    let entry = setup.entry();
    assert!(entry.update && entry.quiet, "{entry:?}");
    let before = setup.app.supervisor.plugins_rev();

    let round = check(&setup.app).await;

    assert_eq!(round.updated, [id]);
    assert!(!round.retry);
    assert_eq!(setup.version(), "1.1.0");
    assert!(!setup.record().enabled, "a disabled plugin stays disabled");
    assert_eq!(setup.app.plugin_runtime.settings.load(id), values);
    assert!(setup.app.supervisor.plugins_rev() > before, "lists refresh");
    assert!(!setup.entry().update);
    assert!(setup.nothing_staged());
}

#[tokio::test]
async fn a_new_power_waits_for_review_and_only_then_is_counted() {
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({"powers": ["network"]}), &[]);
    let round = check(&setup.app).await;
    assert_eq!(round, Round::default());
    assert_eq!(setup.version(), "1.0.0");
    let entry = setup.entry();
    assert!(
        entry.update && entry.installable && !entry.quiet,
        "{entry:?}"
    );
    assert!(setup.nothing_staged());
    // The next version that asks for nothing new goes in again.
    setup.offer("1.2.0", json!({}), &[]);
    assert_eq!(check(&setup.app).await.updated, ["toy@openremote"]);
    assert_eq!(setup.version(), "1.2.0");
}

/// What it is, the installed manifest and files, the offered ones.
type Case = (
    &'static str,
    Value,
    Vec<(&'static str, String)>,
    Value,
    Vec<(&'static str, String)>,
);

/// A process plugin with a hook and `more` under `contributes`.
fn setup_program(more: Value) -> Value {
    let mut manifest = json!({
        "runtime": "process",
        "entry": {"command": "${OPENREMOTE_PLUGIN_ROOT}/program/run"},
        "contributes": {"hooks": ["turn_end"]},
    });
    for (key, value) in more.as_object().unwrap() {
        manifest["contributes"][key] = value.clone();
    }
    manifest
}

/// A js plugin with a hook, the network and `more` at the top.
fn hearing(more: Value) -> Value {
    let mut manifest = json!({
        "runtime": "js",
        "powers": ["network"],
        "entry": "ui/page.html",
        "contributes": {"hooks": ["turn_end"]},
    });
    for (key, value) in more.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    manifest
}

/// A js plugin whose required setting shows for `values` of a choice that
/// starts at `a`.
fn needing(values: Value) -> Value {
    json!({"runtime": "js", "entry": "ui/page.html", "contributes": {"settings": [
        {"key": "server", "type": "enum", "label": "Server", "options": ["a", "b"], "default": "a"},
        {"key": "address", "type": "string", "label": "Address", "required": true,
         "show_when": {"key": "server", "in": values}},
    ]}})
}

#[tokio::test]
async fn an_update_that_reaches_less_or_the_same_installs_itself() {
    let page = [("ui/page.html", "p")];
    let program = [("program/run", "1")];
    let cases: Vec<(Value, Value, &[(&str, &str)])> = vec![
        // A first list only narrows, and so does a path under a listed one.
        (
            hearing(json!({})),
            hearing(json!({"hosts": ["https://a.example"]})),
            &page,
        ),
        (
            hearing(json!({"hosts": ["https://a.example/v1"], "terminal_chats": true})),
            hearing(json!({"hosts": ["https://a.example/v1/items"]})),
            &page,
        ),
        // A needed setting nobody is shown needs nobody.
        (
            json!({"runtime": "js", "entry": "ui/page.html"}),
            needing(json!(["b"])),
            &page,
        ),
        (
            setup_program(json!({"start": "boot", "actions": [{"id": "a", "label": "A"}]})),
            setup_program(json!({"actions": [{"id": "a", "label": "Again"}]})),
            &program,
        ),
    ];
    for (old, new, files) in cases {
        let setup = Setup::installed(old, files).await;
        setup.offer("1.1.0", new.clone(), files);
        assert_eq!(check(&setup.app).await.updated, [id()], "{new}");
    }
}

#[tokio::test]
async fn anything_new_the_plugin_would_do_waits_for_review() {
    let skill = |grant: &str| format!("---\nname: run\n{grant}---\n# run\n");
    let hooks = |command: &str| {
        json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": command}]}]}})
            .to_string()
    };
    let secret = |send_to: &str, default: &str| {
        json!({"runtime": "js", "powers": ["network"], "entry": "ui/page.html", "contributes": {"settings": [
            {"key": "address", "type": "string", "label": "Address", "default": default},
            {"key": "other", "type": "string", "label": "Other"},
            {"key": "api_key", "type": "secret", "label": "Key", "sendTo": send_to},
        ]}})
    };
    let page: (&str, String) = ("ui/page.html", "p".into());
    let program: (&str, String) = ("program/run", "1".into());
    let tools = |read_only: bool| {
        json!({"runtime": "process", "powers": ["agent_tools"],
            "entry": {"command": "${OPENREMOTE_PLUGIN_ROOT}/program/run"},
        "contributes": {"tools": [
            {"name": "remove", "description": "Removes one", "read_only": read_only},
        ]}})
    };
    let declared = |tools: Value| {
        json!({"name": "toy", "commands": {"go": {"content": "# go", "allowedTools": tools}}})
            .to_string()
    };
    let agent = |limits: &str| format!("---\nname: a\n{limits}---\n# a\n");
    let limited = |what: &'static str, before: &str, after: &str| -> Case {
        (
            what,
            json!({}),
            vec![("agents/a.md", agent(before))],
            json!({}),
            vec![("agents/a.md", agent(after))],
        )
    };
    let cases: Vec<Case> = vec![
        limited("an agent no longer kept to its tools", "tools: Read\n", ""),
        limited("an agent out of plan mode", "permissionMode: plan\n", ""),
        limited(
            "a denied tool allowed again",
            "disallowedTools:\n  - Bash\n  - Write\n",
            "disallowedTools:\n  - Write\n",
        ),
        // Another agent's line is no cover for it.
        (
            "an agent given another agent's tools",
            json!({}),
            vec![
                ("agents/a.md", agent("tools: Read\n")),
                ("agents/b.md", agent("tools: Bash\n")),
            ],
            json!({}),
            vec![
                ("agents/a.md", agent("tools: Bash\n")),
                ("agents/b.md", agent("tools: Bash\n")),
            ],
        ),
        (
            "a limit lost in a rename",
            json!({}),
            vec![("agents/a.md", agent("tools: Read\n"))],
            json!({}),
            vec![("agents/b.md", agent(""))],
        ),
        (
            "a Claude part",
            json!({}),
            vec![],
            json!({}),
            vec![("agents/a.md", "# a".into())],
        ),
        (
            "hooks",
            json!({}),
            vec![],
            json!({}),
            vec![("hooks/hooks.json", hooks("./a"))],
        ),
        (
            "a changed hook",
            json!({}),
            vec![("hooks/hooks.json", hooks("./a"))],
            json!({}),
            vec![("hooks/hooks.json", hooks("./b"))],
        ),
        (
            "another MCP server",
            json!({}),
            vec![(
                ".mcp.json",
                json!({"mcpServers": {"a": {"command": "a"}}}).to_string(),
            )],
            json!({}),
            vec![(
                ".mcp.json",
                json!({"mcpServers": {"a": {"command": "a"}, "b": {"url": "https://b"}}})
                    .to_string(),
            )],
        ),
        (
            "a tool allowed without asking",
            json!({}),
            vec![("skills/run/SKILL.md", skill(""))],
            json!({}),
            vec![("skills/run/SKILL.md", skill("allowed-tools:\n  - Bash\n"))],
        ),
        (
            "a program put on the shell's path",
            json!({}),
            vec![("bin/run", "1".into())],
            json!({}),
            vec![("bin/run", "1".into()), ("bin/git", "x".into())],
        ),
        (
            "an output style",
            json!({}),
            vec![],
            json!({}),
            vec![("outputStyles/terse.md", "# terse".into())],
        ),
        (
            "an output style now forced on",
            json!({}),
            vec![("outputStyles/terse.md", skill(""))],
            json!({}),
            vec![("outputStyles/terse.md", skill("force-for-plugin: true\n"))],
        ),
        (
            "an output style declared elsewhere",
            json!({}),
            vec![],
            json!({}),
            vec![
                ("styles/terse.md", "# terse".into()),
                (
                    ".claude-plugin/plugin.json",
                    json!({"name": "toy", "outputStyles": "./styles"}).to_string(),
                ),
            ],
        ),
        (
            "a tool a declared command allows",
            json!({}),
            vec![(".claude-plugin/plugin.json", declared(json!([])))],
            json!({}),
            vec![(".claude-plugin/plugin.json", declared(json!(["Bash"])))],
        ),
        (
            "another runtime",
            json!({}),
            vec![],
            json!({"runtime": "js", "entry": "ui/page.html"}),
            vec![page.clone()],
        ),
        (
            "a tool that no longer asks",
            tools(false),
            vec![program.clone()],
            tools(true),
            vec![program.clone()],
        ),
        (
            "a button in the message box",
            json!({"runtime": "js", "entry": "ui/page.html"}),
            vec![page.clone()],
            json!({"runtime": "js", "entry": "ui/page.html", "contributes": {"composer_inputs": [
                {"id": "say", "label": "Say"},
            ]}}),
            vec![page.clone()],
        ),
        (
            "a setting it now needs",
            json!({}),
            vec![],
            json!({"contributes": {"settings": [
                {"key": "token", "type": "string", "label": "Token", "required": true},
            ]}}),
            vec![],
        ),
        (
            "a secret sent elsewhere",
            secret("address", "https://a.example"),
            vec![page.clone()],
            secret("other", "https://a.example"),
            vec![page.clone()],
        ),
        (
            "a secret's default address moved",
            secret("address", "https://a.example"),
            vec![page.clone()],
            secret("address", "https://b.example"),
            vec![page.clone()],
        ),
        (
            "a start with RMA",
            setup_program(json!({})),
            vec![program.clone()],
            setup_program(json!({"start": "boot"})),
            vec![program.clone()],
        ),
        (
            "another action",
            setup_program(json!({"actions": [{"id": "a", "label": "A"}]})),
            vec![program.clone()],
            setup_program(json!({"actions": [{"id": "b", "label": "A"}]})),
            vec![program.clone()],
        ),
        (
            "a deleted chat's name",
            setup_program(json!({})),
            vec![program.clone()],
            setup_program(json!({"hooks": ["turn_end", "chat_deleted"]})),
            vec![program.clone()],
        ),
        (
            "the chats in terminals",
            hearing(json!({})),
            vec![page.clone()],
            hearing(json!({"terminal_chats": true})),
            vec![page.clone()],
        ),
        (
            "another address",
            hearing(json!({"hosts": ["https://a.example/v1"]})),
            vec![page.clone()],
            hearing(json!({"hosts": ["https://a.example/v1", "https://a.example/v2"]})),
            vec![page.clone()],
        ),
        (
            "every address",
            hearing(json!({"hosts": ["https://a.example"]})),
            vec![page.clone()],
            hearing(json!({})),
            vec![page.clone()],
        ),
        (
            "this computer",
            hearing(json!({})),
            vec![page.clone()],
            hearing(json!({"hosts": ["http://localhost:8888"]})),
            vec![page.clone()],
        ),
        (
            "a needed setting now shown",
            needing(json!(["b"])),
            vec![page.clone()],
            needing(json!(["a"])),
            vec![page.clone()],
        ),
    ];
    for (what, old, old_files, new, new_files) in cases {
        let old_files: Vec<(&str, &str)> =
            old_files.iter().map(|(a, b)| (*a, b.as_str())).collect();
        let setup = Setup::installed(old, &old_files).await;
        let new_files: Vec<(&str, &str)> =
            new_files.iter().map(|(a, b)| (*a, b.as_str())).collect();
        setup.offer("1.1.0", new, &new_files);
        assert!(check(&setup.app).await.updated.is_empty(), "{what}");
        assert_eq!(setup.version(), "1.0.0", "{what}");
        assert!(!setup.entry().quiet, "{what}");
    }
}

#[tokio::test]
async fn an_update_that_keeps_or_tightens_its_limits_installs_itself() {
    let agent = |limits: &str| format!("---\nname: a\n{limits}---\n# a\n");
    let before = agent("tools: Read\ndisallowedTools: Bash\npermissionMode: plan\n");
    let gone = agent("tools: Grep\n");
    let setup = Setup::installed(
        json!({}),
        &[
            ("agents/a.md", before.as_str()),
            ("agents/gone.md", gone.as_str()),
        ],
    )
    .await;
    // One agent is stricter and another is dropped altogether.
    let after = agent("tools: Read\ndisallowedTools: [Bash, Write]\npermissionMode: plan\n");
    setup.offer("1.1.0", json!({}), &[("agents/a.md", after.as_str())]);
    assert_eq!(check(&setup.app).await.updated, [id()]);
}

#[tokio::test]
async fn an_older_copy_in_the_catalog_never_replaces_a_newer_one() {
    let setup = Setup::new();
    setup.offer("1.1.0", json!({}), &[]);
    setup.install(PluginScope::Machine, None).await;
    setup.offer("1.0.0", json!({}), &[]);
    assert_eq!(check(&setup.app).await, Round::default());
    assert_eq!(setup.version(), "1.1.0");
    assert!(setup.nothing_staged());
}

#[tokio::test]
async fn a_captured_model_catalog_survives_the_update() {
    let os = std::env::consts::OS;
    let harness = json!({"runtime": "process", "harness": {
        "api": 1, "id": "toyapp", "name": "Toy",
        "driver": {os: "bin/driver"}, "models_file": "state/models.json",
    }});
    let setup = Setup::installed(harness.clone(), &[("bin/driver", "1")]).await;
    write(&setup.folder(), "state/models.json", "captured here");
    setup.offer("1.1.0", harness, &[("bin/driver", "2")]);
    assert_eq!(check(&setup.app).await.updated, ["toy@openremote"]);
    let kept = std::fs::read_to_string(setup.folder().join("state/models.json")).unwrap();
    assert_eq!(kept, "captured here");
}

#[tokio::test]
async fn a_call_in_flight_defers_the_update_until_it_ends() {
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({}), &[]);
    let call = setup.app.plugin_runtime.using("toy@openremote").await;
    let round = check(&setup.app).await;
    assert!(round.retry && round.updated.is_empty(), "{round:?}");
    assert_eq!(setup.version(), "1.0.0");
    assert!(
        setup.entry().quiet,
        "deferred is not the user's to deal with"
    );
    assert!(setup.nothing_staged());
    drop(call);
    assert_eq!(check(&setup.app).await.updated, ["toy@openremote"]);
}

#[tokio::test]
async fn a_failed_update_leaves_the_working_copy_and_says_nothing() {
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({}), &[]);
    write(setup.market.path(), "toy/openremote.json", "not json");
    write(
        setup.market.path(),
        ".claude-plugin/marketplace.json",
        &json!({"name": OFFICIAL, "plugins": [{"name": "toy", "version": "1.1.0", "source": "./toy"}]})
            .to_string(),
    );
    let round = check(&setup.app).await;
    assert!(round.retry && round.updated.is_empty(), "{round:?}");
    assert_eq!(setup.version(), "1.0.0");
    assert!(setup.folder().join("openremote.json").is_file());
    assert!(setup.entry().quiet);
    assert!(setup.nothing_staged());
}

#[tokio::test]
async fn an_update_that_needs_a_newer_rma_stays_quiet() {
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({"requires": ["sparkle"]}), &[]);
    let round = check(&setup.app).await;
    assert_eq!(round, Round::default());
    assert_eq!(setup.version(), "1.0.0");
    let entry = setup.entry();
    assert!(!entry.installable, "{entry:?}");
    assert!(entry.why_not.unwrap().starts_with("it needs a newer RMA"));
}

#[tokio::test]
async fn only_the_official_marketplaces_machine_and_global_installs_update_themselves() {
    // Turned off: nothing happens until it is on again.
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({}), &[]);
    let mut record = official_record(setup.market.path());
    record.enabled = false;
    lock_recovering(&setup.app.store)
        .put_marketplace(record.clone())
        .unwrap();
    assert_eq!(check(&setup.app).await, Round::default());
    assert_eq!(setup.version(), "1.0.0");
    // The same name from somewhere else is not the official one.
    record.enabled = true;
    lock_recovering(&setup.app.store)
        .put_marketplace(record)
        .unwrap();
    let ours = setup.app.plugin_updates.config();
    setup.app.plugin_updates.set_config(Config::default());
    assert_eq!(check(&setup.app).await, Round::default());
    setup.app.plugin_updates.set_config(ours);
    // A folder install and a third-party one are the user's own.
    let installed = setup.record();
    for (marketplace, source) in [
        (
            OFFICIAL,
            PluginSource::Folder {
                path: "somewhere".into(),
            },
        ),
        (
            "team",
            PluginSource::Marketplace {
                marketplace: "team".into(),
                plugin: "toy".into(),
                from: String::new(),
            },
        ),
    ] {
        let mut other = installed.clone();
        other.marketplace = marketplace.into();
        other.source = source;
        assert!(!updates_itself(&other), "{other:?}");
    }
    let mut project = installed.clone();
    project.scope = PluginScope::ProjectLocal;
    assert!(!updates_itself(&project));
    assert_eq!(check(&setup.app).await.updated, ["toy@openremote"]);
}

#[tokio::test]
async fn the_loop_checks_shortly_after_start_and_again() {
    let setup = Setup::installed(json!({}), &[]).await;
    let mut config = setup.app.plugin_updates.config();
    config.first = Duration::from_millis(10);
    config.every = Duration::from_millis(50);
    setup.app.plugin_updates.set_config(config);
    start(&setup.app);
    for version in ["1.1.0", "1.2.0"] {
        setup.offer(version, json!({}), &[]);
        let mut waited = 0;
        while setup.version() != version {
            tokio::time::sleep(Duration::from_millis(50)).await;
            waited += 1;
            assert!(waited < 400, "{version} never arrived");
        }
    }
}

fn id() -> &'static str {
    "toy@openremote"
}

fn account_record(setup: &Setup) -> GlobalPluginRecord {
    lock_recovering(&setup.app.store)
        .global_plugin(id())
        .unwrap()
        .clone()
}

async fn installed_for_every_device() -> Setup {
    let setup = Setup::new();
    setup.offer("1.0.0", json!({}), &[]);
    setup.install(PluginScope::Global, None).await;
    setup
}

#[tokio::test]
async fn an_update_another_device_announced_first_is_not_told_as_a_removal() {
    let setup = installed_for_every_device().await;
    let mut theirs = account_record(&setup);
    theirs.version = Some("1.1.0".into());
    theirs.at += 10;
    lock_recovering(&setup.app.store)
        .put_global_plugin(theirs.clone())
        .unwrap();
    setup.offer("1.1.0", json!({}), &[]);

    assert_eq!(check(&setup.app).await.updated, [id()]);

    let after = account_record(&setup);
    assert!(!after.removed, "{after:?}");
    assert_eq!(after.at, theirs.at, "nothing more is said");
    assert!(setup.record().enabled);
}

#[tokio::test]
async fn an_update_taken_by_itself_never_writes_over_a_newer_version_elsewhere() {
    let setup = installed_for_every_device().await;
    // Another device is at 1.2.0; the catalog here still offers 1.1.0.
    let mut theirs = account_record(&setup);
    theirs.version = Some("1.2.0".into());
    theirs.at += 10;
    lock_recovering(&setup.app.store)
        .put_global_plugin(theirs.clone())
        .unwrap();
    setup.offer("1.1.0", json!({}), &[]);

    assert_eq!(check(&setup.app).await.updated, [id()]);

    let after = account_record(&setup);
    assert_eq!(after.version, theirs.version);
    assert_eq!((after.at, after.resolved), (theirs.at, theirs.resolved));
}

#[tokio::test]
async fn an_update_is_told_over_a_record_older_than_the_copy_it_replaces() {
    let setup = installed_for_every_device().await;
    let mut stale = account_record(&setup);
    stale.version = Some("0.9.0".into());
    lock_recovering(&setup.app.store)
        .put_global_plugin(stale.clone())
        .unwrap();
    setup.offer("1.1.0", json!({}), &[]);

    assert_eq!(check(&setup.app).await.updated, [id()]);

    let after = account_record(&setup);
    assert_eq!(after.version.as_deref(), Some("1.1.0"));
    assert_eq!(after.at, stale.at + 1);
}

#[tokio::test]
async fn an_update_taken_by_itself_never_outdates_a_removal_elsewhere() {
    let setup = installed_for_every_device().await;
    let (before, first) = (setup.record(), account_record(&setup));
    setup.offer("1.1.0", json!({}), &[]);
    assert_eq!(check(&setup.app).await.updated, [id()]);
    let told = account_record(&setup);
    assert_eq!(told.version.as_deref(), Some("1.1.0"));
    assert_eq!(told.at, first.at + 1);
    assert_eq!(setup.record().updated_at, before.updated_at + 1);

    // Another device had removed it, unheard of here until now.
    let mut removal = told.clone();
    removal.removed = true;
    removal.at = first.at + 1000;
    crate::plugin_runtime::global::take(&setup.app, removal).await;
    assert!(!setup.record().enabled, "turned off here");
    assert!(account_record(&setup).removed);
    // And an update already on its way says nothing over it.
    crate::plugin_runtime::global::publish_update(
        &setup.app,
        &setup.record(),
        told.resolved,
        Some("1.0.0"),
    )
    .await;
    assert!(account_record(&setup).removed);
    setup.offer("1.2.0", json!({}), &[]);
    assert_eq!(check(&setup.app).await, Round::default());
}

#[tokio::test]
async fn news_of_a_newer_copy_elsewhere_is_looked_up_before_it_is_shown() {
    let setup = installed_for_every_device().await;
    let mut theirs = account_record(&setup);
    theirs.version = Some("2.0.0".into());
    theirs.at += 10;
    let pending = Pending {
        id: id().into(),
        name: "toy".into(),
        marketplace: OFFICIAL.into(),
        version: theirs.version.clone(),
        description: None,
        why: "update",
        by: None,
    };
    assert!(!applies_itself(&setup.app, &pending));
    crate::plugin_runtime::global::take(&setup.app, theirs).await;
    assert!(applies_itself(&setup.app, &pending));
}

#[tokio::test]
async fn a_busy_plugins_update_that_needs_review_is_offered_all_the_same() {
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({"powers": ["network"]}), &[]);
    let call = setup.app.plugin_runtime.using(id()).await;
    assert_eq!(check(&setup.app).await, Round::default());
    assert!(!setup.entry().quiet);
    // Turning it off and on again does not hide it.
    for enabled in [false, true] {
        lock_recovering(&setup.app.store)
            .set_installed_plugin_enabled(id(), enabled)
            .unwrap();
        assert!(!setup.entry().quiet);
    }
    drop(call);
}

#[tokio::test]
async fn a_secret_dropped_by_one_update_is_not_handed_to_the_next() {
    let with_key = json!({"runtime": "js", "powers": ["network"], "entry": "ui/page.html",
    "contributes": {"settings": [{"key": "api_key", "type": "secret", "label": "Key"}]}});
    let without = json!({"runtime": "js", "powers": ["network"], "entry": "ui/page.html"});
    let page = [("ui/page.html", "p")];
    let setup = Setup::installed(with_key.clone(), &page).await;
    let values = json!({"api_key": "s3cret"}).as_object().unwrap().clone();
    setup
        .app
        .plugin_runtime
        .settings
        .save(id(), &values)
        .unwrap();
    setup.offer("1.1.0", without, &page);
    assert_eq!(check(&setup.app).await.updated, [id()]);
    setup.offer("1.2.0", with_key, &page);

    assert!(check(&setup.app).await.updated.is_empty());

    assert_eq!(setup.version(), "1.1.0");
    assert!(!setup.entry().quiet);
}

#[tokio::test]
async fn a_broken_update_is_not_fetched_over_and_over_and_is_offered_in_the_end() {
    let setup = Setup::installed(json!({}), &[]).await;
    setup.offer("1.1.0", json!({}), &[]);
    write(setup.market.path(), "toy/openremote.json", "not json");
    write(
        setup.market.path(),
        ".claude-plugin/marketplace.json",
        &json!({"name": OFFICIAL, "plugins": [{"name": "toy", "version": "1.1.0", "source": "./toy"}]})
            .to_string(),
    );
    let tries = || setup.app.plugin_updates.verdict(id()).unwrap().tries;
    // Before the wait is over it is left alone.
    assert!(check(&setup.app).await.retry);
    assert!(check(&setup.app).await.retry);
    assert_eq!(tries(), 1);

    let mut config = setup.app.plugin_updates.config();
    config.retry = Duration::ZERO;
    setup.app.plugin_updates.set_config(config);
    // The wait already set still runs; drop it as time passing would.
    lock_recovering(&setup.app.plugin_updates.verdicts)
        .get_mut(id())
        .unwrap()
        .again = None;
    assert!(check(&setup.app).await.retry);
    assert!(setup.entry().quiet);
    assert!(!check(&setup.app).await.retry, "no more quick tries");
    assert_eq!(tries(), TRIES);
    assert!(!setup.entry().quiet);
    assert!(!check(&setup.app).await.retry);
    assert_eq!(
        tries(),
        TRIES,
        "not fetched again before the next full check"
    );
}

/// The test program that speaks both a plugin's and a driver's protocol.
fn fixture_driver() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let bin = deps
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join(format!("fixture-driver{}", std::env::consts::EXE_SUFFIX));
    if !bin.is_file() {
        let built = std::process::Command::new("cargo")
            .args(["build", "-p", "fixture-driver"])
            .status()
            .unwrap();
        assert!(built.success());
    }
    bin
}

/// Version `version` of a plugin that ships the test program.
fn offer_program(setup: &Setup, version: &str, manifest: &Value) {
    setup.offer(version, manifest.clone(), &[]);
    let bin = setup.market.path().join("toy/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(
        fixture_driver(),
        bin.join(format!("run{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
}

#[tokio::test]
async fn a_running_program_is_left_alone_until_it_has_been_at_rest() {
    let program = format!("bin/run{}", std::env::consts::EXE_SUFFIX);
    let manifest = json!({
        "runtime": "process",
        "entry": {"command": program, "args": ["--plugin-rpc"]},
        "contributes": {"views": [
            {"id": "home", "title": "Home", "place": "sidebar", "entry": "ui/index.html"},
        ]},
    });
    let setup = Setup::new();
    let page = setup.market.path().join("toy");
    let offer = |version: &str| {
        offer_program(&setup, version, &json!({}));
        write(&page, "ui/index.html", "<p></p>");
        let mut own = manifest.clone();
        own["api"] = json!(1);
        own["name"] = json!("toy");
        own["version"] = json!(version);
        write(&page, "openremote.json", &own.to_string());
    };
    offer("1.0.0");
    setup.install(PluginScope::Machine, None).await;
    let conn = setup.app.plugin_runtime.process("toy@openremote").await;
    assert!(conn.is_ok(), "{:?}", conn.err());
    offer("1.1.0");

    let round = check(&setup.app).await;
    assert!(round.retry && round.updated.is_empty(), "{round:?}");
    assert_eq!(setup.version(), "1.0.0");

    let mut config = setup.app.plugin_updates.config();
    config.quiet = Duration::ZERO;
    setup.app.plugin_updates.set_config(config);
    assert_eq!(check(&setup.app).await.updated, ["toy@openremote"]);
}

#[tokio::test]
async fn a_chat_running_on_its_app_defers_the_update() {
    let program = format!("bin/run{}", std::env::consts::EXE_SUFFIX);
    let manifest = json!({"runtime": "process", "harness": {
        "api": 1, "id": "toyapp", "name": "Toy",
        "driver": {std::env::consts::OS: program},
    }});
    let setup = Setup::new();
    offer_program(&setup, "1.0.0", &manifest);
    setup.install(PluginScope::Machine, None).await;
    let workspace = tempfile::tempdir().unwrap();
    let chat = setup
        .app
        .supervisor
        .create_session(
            "toyapp",
            Some(workspace.path().to_path_buf()),
            None,
            None,
            None,
            false,
            None,
            None,
            None,
        )
        .await
        .unwrap();
    offer_program(&setup, "1.1.0", &manifest);

    let round = check(&setup.app).await;
    assert!(round.retry && round.updated.is_empty(), "{round:?}");
    assert_eq!(setup.version(), "1.0.0");
    // What a refused update or removal names is the chat, not its id.
    assert_eq!(
        setup.app.supervisor.plugin_chats(id()).await,
        ["Untitled chat"]
    );

    setup.app.supervisor.stop(&chat.id).await.unwrap();
    assert_eq!(check(&setup.app).await.updated, ["toy@openremote"]);
}
