//! Plugins from OpenRemote's own marketplace keep themselves up to date, in
//! the daemon, so it works with no console open.
//!
//! A new version goes in by itself only when it asks for nothing new: the
//! staged folder is read against the install record the user approved
//! (`asks_for_more`). Anything else waits for the user's review, as every
//! other plugin's update does. Third-party marketplaces, direct installs and
//! project copies are never touched, and nothing is replaced while it is in
//! use.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::Duration;

use openremote_core::{
    GlobalPluginRecord, InstalledPlugin, MarketplaceRecord, MarketplaceSource, PluginScope,
    PluginSource, SessionStatus, SettingField, SettingKind,
};
use serde::Serialize;
use serde_json::{Map, Value};

use super::global::Pending;
use super::install::Word;
use super::js::goes_to;
use super::manifest::{check_value, on_this_computer, shown};
use crate::app::App;
use crate::marketplace::{EntryView, OFFICIAL, OFFICIAL_REPO};
use crate::plugins::{Manifest, SourceRequest};
use crate::supervisor::lock_recovering;

/// When the checks run, and which marketplace is OpenRemote's own.
#[derive(Clone, Debug)]
pub struct Config {
    /// Where the official marketplace must come from to be trusted here.
    pub official: MarketplaceSource,
    /// From the daemon's start to the first check.
    pub first: Duration,
    /// Between checks, each of which refreshes the catalog.
    pub every: Duration,
    /// Until an update that was deferred or failed is tried again.
    pub retry: Duration,
    /// A running plugin program is busy until it has said and been asked
    /// nothing for this long.
    pub quiet: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            official: MarketplaceSource::Github {
                repo: OFFICIAL_REPO.to_string(),
                reference: None,
            },
            first: Duration::from_secs(60),
            every: Duration::from_secs(4 * 60 * 60),
            retry: Duration::from_secs(10 * 60),
            quiet: Duration::from_secs(15 * 60),
        }
    }
}

/// Failed fetches of one offered version before it is offered to the user
/// too, and tried again no sooner than the next full check.
const TRIES: u32 = 3;

/// What the last look at one offered version found, when it was not
/// installed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// It asks for something new: the user's review.
    Review,
    /// It needs a newer RMA, in these words.
    Newer(String),
    /// The fetched copy is the installed one.
    Same,
    /// It asks for nothing new and goes in once the plugin is at rest.
    Waiting,
    /// It could not be fetched, read or put in place.
    Broken,
}

#[derive(Clone, Debug)]
struct Verdict {
    /// What was looked at: the catalog entry, what it points at and the
    /// installed copy. A change to any of them is looked at afresh.
    key: String,
    /// The offered version and the installed copy it was judged against,
    /// which is all a catalog listing knows. Turning the plugin off or on
    /// changes neither, so the answer holds.
    version: Option<String>,
    installed: (Option<String>, Option<String>),
    outcome: Outcome,
    /// For `Broken`: how often in a row, and when to fetch it again.
    tries: u32,
    again: Option<tokio::time::Instant>,
}

impl Verdict {
    /// Whether it says anything of this installed copy and offered version.
    fn is_about(&self, plugin: &InstalledPlugin, version: Option<&str>) -> bool {
        self.version.as_deref() == version
            && self.installed == (plugin.version.clone(), plugin.resolved.clone())
    }

    /// Whether the user is offered this update, to review or to try.
    fn needs_user(&self) -> bool {
        match self.outcome {
            Outcome::Review | Outcome::Newer(_) => true,
            Outcome::Broken => self.tries >= TRIES,
            Outcome::Same | Outcome::Waiting => false,
        }
    }
}

#[derive(Default)]
pub struct AutoUpdates {
    config: RwLock<Config>,
    verdicts: StdMutex<HashMap<String, Verdict>>,
    /// Held while a plugin's folder is placed or removed, so an update and
    /// the user's own install or removal never cross.
    pub(crate) placing: tokio::sync::Mutex<()>,
    checking: tokio::sync::Mutex<()>,
    /// Plugins another device just said it has a newer copy of: the catalog
    /// is read again for them before anything is said to the user.
    owed: StdMutex<HashSet<String>>,
    /// Ends the loop's wait early.
    woken: Arc<tokio::sync::Notify>,
}

impl AutoUpdates {
    pub fn config(&self) -> Config {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_config(&self, config: Config) {
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = config;
    }

    /// Look again now rather than at the next round.
    pub fn wake(&self) {
        self.woken.notify_one();
    }

    fn owed(&self) -> HashSet<String> {
        lock_recovering(&self.owed).clone()
    }

    fn verdict(&self, id: &str) -> Option<Verdict> {
        lock_recovering(&self.verdicts).get(id).cloned()
    }

    /// Kept for the next round; true when the answer is new.
    fn judge(&self, id: &str, verdict: Verdict) -> bool {
        let new = verdict.outcome.clone();
        lock_recovering(&self.verdicts)
            .insert(id.to_string(), verdict)
            .is_none_or(|old| old.outcome != new)
    }
}

/// What one round did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Round {
    pub updated: Vec<String>,
    /// Something was in use or failed: worth another try before the next
    /// full check.
    pub retry: bool,
}

/// The background loop.
pub fn start(app: &Arc<App>) {
    let weak = Arc::downgrade(app);
    let first = app.plugin_updates.config().first;
    let woken = Arc::clone(&app.plugin_updates.woken);
    tokio::spawn(async move {
        tokio::time::sleep(first).await;
        let mut refreshed: Option<tokio::time::Instant> = None;
        loop {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let config = app.plugin_updates.config();
            let mut retry = false;
            let owed = app.plugin_updates.owed();
            if !owed.is_empty() || refreshed.is_none_or(|at| at.elapsed() >= config.every) {
                if refresh(&app).await {
                    refreshed = Some(tokio::time::Instant::now());
                } else {
                    retry = true;
                }
                // Read or not, what there is to say about them is said now.
                if !owed.is_empty() {
                    lock_recovering(&app.plugin_updates.owed).retain(|id| !owed.contains(id));
                    app.supervisor.plugins_changed();
                }
            }
            retry |= check(&app).await.retry;
            drop(app);
            tokio::select! {
                _ = tokio::time::sleep(if retry { config.retry } else { config.every }) => {}
                _ = woken.notified() => {}
            }
        }
    });
}

/// The account heard of a Global plugin from another device. A newer copy
/// of one that updates itself here is fetched from the marketplace now, not
/// at the next round.
pub(super) fn heard(app: &App, record: &GlobalPluginRecord) {
    let id = record.id();
    let newer = !record.removed
        && official(app).is_some()
        && candidates(app)
            .iter()
            .any(|p| p.id() == id && p.version != record.version);
    if newer {
        lock_recovering(&app.plugin_updates.owed).insert(id);
        app.plugin_updates.wake();
    }
}

/// OpenRemote's marketplace, when it is on and comes from where it should.
fn official(app: &App) -> Option<MarketplaceRecord> {
    let source = app.plugin_updates.config().official;
    let store = lock_recovering(&app.store);
    // A marketplace added under another spelling of the name, before that
    // was refused, shares its cached catalog's folder: nothing in there is
    // taken on trust while it is here.
    if store
        .marketplaces()
        .iter()
        .any(|m| m.name != OFFICIAL && crate::marketplace::same_name(&m.name, OFFICIAL))
    {
        return None;
    }
    store
        .marketplace(OFFICIAL)
        .ok()
        .filter(|record| record.enabled && record.source == source)
        .cloned()
}

/// Whether this installed copy is one that updates itself: from the official
/// marketplace, for this machine or for every device.
fn updates_itself(plugin: &InstalledPlugin) -> bool {
    matches!(plugin.scope, PluginScope::Machine | PluginScope::Global)
        && plugin.marketplace == OFFICIAL
        && matches!(&plugin.source, PluginSource::Marketplace { marketplace, .. } if marketplace == OFFICIAL)
}

fn candidates(app: &App) -> Vec<InstalledPlugin> {
    let store = lock_recovering(&app.store);
    store
        .installed_plugins()
        .into_iter()
        .filter(|p| updates_itself(p))
        // Another device removed it from the account: an update here would
        // bring it back.
        .filter(|p| {
            p.scope != PluginScope::Global
                || !store.global_plugin(&p.id()).is_some_and(|r| r.removed)
        })
        .cloned()
        .collect()
}

/// Refresh the official catalog, only when something here came from it.
/// False when it could not be fetched.
pub async fn refresh(app: &Arc<App>) -> bool {
    if official(app).is_none() || candidates(app).is_empty() {
        return true;
    }
    match crate::http::refresh_record(app, OFFICIAL).await {
        Ok(record) => {
            app.supervisor.plugins_changed();
            if let Some(why) = &record.error {
                eprintln!("plugin updates: {OFFICIAL} was not refreshed: {why}");
            }
            record.error.is_none()
        }
        Err((_, why)) => {
            eprintln!("plugin updates: {OFFICIAL} was not refreshed: {why}");
            false
        }
    }
}

/// Apply every update that may go in by itself, from the cached catalog.
pub async fn check(app: &Arc<App>) -> Round {
    let _one = app.plugin_updates.checking.lock().await;
    let mut round = Round::default();
    let Some(market) = official(app) else {
        return round;
    };
    let installed = candidates(app);
    if installed.is_empty() {
        return round;
    }
    let Ok(catalog) = crate::marketplace::read_catalog(&app.marketplaces.catalog_dir(&market))
    else {
        return round;
    };
    let files = app.marketplaces.files(&market);
    let views = crate::marketplace::entry_views(
        &market,
        &catalog,
        files.as_deref(),
        &installed,
        &crate::http::builtin_ids(app),
    );
    for plugin in installed {
        let id = plugin.id();
        let Some(view) = views
            .iter()
            .find(|v| v.id == id && v.update && v.installable)
        else {
            continue;
        };
        let Some(entry) = catalog.entry(&plugin.name) else {
            continue;
        };
        let folder = match crate::marketplace::entry_source(entry, catalog.plugin_root.as_deref()) {
            Ok(crate::marketplace::EntrySource::Relative(path)) => files
                .as_ref()
                .and_then(|root| crate::plugins::content_hash(&root.join(path)).ok()),
            _ => None,
        };
        let key = format!(
            "{entry}|{:?}|{:?}|{:?}|{folder:?}",
            market.heads.get(&plugin.name),
            plugin.version,
            plugin.resolved
        );
        let (mut waiting, mut tries) = (false, 0);
        if let Some(held) = app.plugin_updates.verdict(&id).filter(|v| v.key == key) {
            match held.outcome {
                Outcome::Waiting => waiting = true,
                Outcome::Broken => {
                    if held
                        .again
                        .is_some_and(|at| tokio::time::Instant::now() < at)
                    {
                        round.retry |= held.tries < TRIES;
                        continue;
                    }
                    tries = held.tries;
                }
                Outcome::Review | Outcome::Newer(_) | Outcome::Same => continue,
            }
        }
        let judged = |outcome| Verdict {
            key: key.clone(),
            version: view.version.clone(),
            installed: (plugin.version.clone(), plugin.resolved.clone()),
            outcome,
            tries: 0,
            again: None,
        };
        match apply(app, &plugin, waiting).await {
            Applied::Updated(version) => {
                eprintln!(
                    "plugin {id}: updated by itself to {}",
                    version.as_deref().unwrap_or("the new copy")
                );
                lock_recovering(&app.plugin_updates.verdicts).remove(&id);
                app.supervisor.plugins_changed();
                round.updated.push(id);
            }
            Applied::Kept(outcome, why) => {
                eprintln!("plugin {id}: not updated by itself: {why}");
                if app.plugin_updates.judge(&id, judged(outcome)) {
                    app.supervisor.plugins_changed();
                }
            }
            Applied::InUse(why) => {
                eprintln!("plugin {id}: its update waits: {why}");
                app.plugin_updates.judge(&id, judged(Outcome::Waiting));
                round.retry = true;
            }
            Applied::Failed(why) => {
                eprintln!("plugin {id}: its update failed, the installed copy stays: {why}");
                let config = app.plugin_updates.config();
                let tries = tries + 1;
                let wait = if tries < TRIES {
                    (config.retry * 2u32.pow(tries - 1)).min(config.every)
                } else {
                    config.every
                };
                app.plugin_updates.judge(
                    &id,
                    Verdict {
                        tries,
                        again: Some(tokio::time::Instant::now() + wait),
                        ..judged(Outcome::Broken)
                    },
                );
                if tries == TRIES {
                    app.supervisor.plugins_changed();
                }
                round.retry |= tries < TRIES;
            }
        }
    }
    round
}

enum Applied {
    Updated(Option<String>),
    Kept(Outcome, String),
    InUse(String),
    Failed(String),
}

/// Fetch one update, read it, and install it if it asks for nothing new and
/// the plugin is at rest. `waiting`: it was read already and asks for
/// nothing new.
async fn apply(app: &Arc<App>, plugin: &InstalledPlugin, waiting: bool) -> Applied {
    let old = crate::plugins::plugin_dir(&app.data_dir, &plugin.marketplace, &plugin.name);
    // A busy plugin's update is still read once, so one that needs the user
    // is offered however busy it is; after that nothing is fetched until it
    // could take it.
    if waiting {
        if let Some(why) = in_use(app, plugin, &old).await {
            return Applied::InUse(why);
        }
    }
    let source = SourceRequest::Marketplace {
        marketplace: plugin.marketplace.clone(),
        plugin: plugin.name.clone(),
        approve_command: None,
    };
    let request = match crate::http::resolve_stage(app, source) {
        Ok(crate::http::Resolved::Fetch(request)) => *request,
        Ok(crate::http::Resolved::NeedsCommand(_)) => {
            return Applied::Kept(Outcome::Review, "it now runs a command to install".into());
        }
        Err((_, why)) => return Applied::Failed(why),
    };
    if crate::http::unpinned(app, &request) {
        return Applied::Kept(
            Outcome::Review,
            "this computer requires SHA-256 pinning".into(),
        );
    }
    let staged = app
        .plugins
        .stage(request, crate::http::builtin_ids(app))
        .await;
    let staged = match staged {
        Ok((stage, _, _)) => app.plugins.take_staged(&stage),
        Err(e) => {
            let why = e.to_string();
            return if why.starts_with("it needs a newer RMA") {
                Applied::Kept(Outcome::Newer(why.clone()), why)
            } else {
                Applied::Failed(why)
            };
        }
    };
    let Some(staged) = staged else {
        return Applied::Failed("the fetched copy is gone".into());
    };
    let keep = |staged, applied| {
        app.plugins.discard(staged);
        applied
    };
    if staged.resolved.is_some() && staged.resolved == plugin.resolved {
        return keep(
            staged,
            Applied::Kept(Outcome::Same, "it is the installed copy".into()),
        );
    }
    // A copy from another device may be ahead of this device's catalog.
    let version = |v: &Option<String>| v.as_deref().and_then(|v| semver::Version::parse(v).ok());
    if let (Some(offered), Some(have)) =
        (version(&staged.manifest.version), version(&plugin.version))
    {
        if offered < have {
            return keep(
                staged,
                Applied::Kept(Outcome::Same, "the installed copy is newer".into()),
            );
        }
    }
    let stored = app.plugin_runtime.settings.load(&plugin.id());
    if let Some(why) = asks_for_more(plugin, &old, &staged.manifest, staged.root(), &stored) {
        return keep(staged, Applied::Kept(Outcome::Review, why));
    }

    if let Some(why) = in_use(app, plugin, &old).await {
        return keep(staged, Applied::InUse(why));
    }

    let _placing = app.plugin_updates.placing.lock().await;
    let id = plugin.id();
    // Another device may have removed it while it was being fetched.
    let unchanged = candidates(app).iter().any(|now| {
        now.id() == id && now.updated_at == plugin.updated_at && now.resolved == plugin.resolved
    });
    if !unchanged || official(app).is_none() {
        return keep(
            staged,
            Applied::InUse("it or its marketplace changed meanwhile".into()),
        );
    }
    // Calls into it are held off from here until the new copy is in place.
    let Some(claim) = app.plugin_runtime.claim(&id) else {
        return keep(staged, Applied::InUse("a call to it is running".into()));
    };
    if let Some(why) = in_use(app, plugin, &old).await {
        return keep(staged, Applied::InUse(why));
    }
    let version = staged.manifest.version.clone();
    match super::install::place(app, staged, plugin.scope, None, Word::Automatic(claim)).await {
        Ok(_) => Applied::Updated(version),
        Err((_, why)) => Applied::Failed(why),
    }
}

async fn in_use(app: &Arc<App>, plugin: &InstalledPlugin, dir: &Path) -> Option<String> {
    let id = plugin.id();
    if !app.supervisor.plugin_chats(&id).await.is_empty() {
        return Some("a chat is running on its App".into());
    }
    let quiet = app.plugin_updates.config().quiet;
    if app
        .plugin_runtime
        .processes
        .idle_for(&id)
        .await
        .is_some_and(|idle| idle < quiet)
    {
        return Some("its program is at work".into());
    }
    // A Claude turn under way may be running this plugin's skills, hooks or
    // servers.
    let claude_parts = crate::plugins::read_manifest(dir, &[])
        .is_ok_and(|manifest| !manifest.claude_parts.is_empty());
    let working = || {
        app.supervisor.sessions().into_iter().any(|s| {
            s.harness == "claude"
                && matches!(
                    s.status,
                    SessionStatus::Starting | SessionStatus::Working | SessionStatus::Waiting
                )
        })
    };
    (plugin.enabled && claude_parts && working()).then(|| "a chat may be using it".into())
}

/// What a new version would hear, start, offer or reach that the record the
/// user approved does not hold, its powers aside.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct NewReach {
    pub hooks: Vec<String>,
    pub start: bool,
    /// The ids of actions it adds.
    pub actions: Vec<String>,
    pub hosts: Vec<String>,
    /// It no longer keeps to a list of addresses.
    pub any_host: bool,
    pub terminal_chats: bool,
}

impl NewReach {
    pub fn of(record: &InstalledPlugin, new: &Manifest) -> Self {
        let had = &record.contributes;
        let adds = &new.contributes;
        // With no list a request reaches the public internet, so a first
        // list adds only what is on this computer.
        let reached = |host: &String| match &record.hosts {
            Some(had) => had.iter().any(|old| goes_to(host, old)),
            None => !on_this_computer(host),
        };
        Self {
            hooks: adds
                .hooks
                .iter()
                .filter(|hook| !had.hooks.contains(hook))
                .cloned()
                .collect(),
            start: adds.start.is_some() && adds.start != had.start,
            actions: adds
                .actions
                .iter()
                .filter(|action| !had.actions.iter().any(|old| old.id == action.id))
                .map(|action| action.id.clone())
                .collect(),
            hosts: new
                .hosts
                .iter()
                .flatten()
                .filter(|host| !reached(host))
                .cloned()
                .collect(),
            any_host: record.hosts.is_some() && new.hosts.is_none(),
            terminal_chats: new.terminal_chats && !record.terminal_chats,
        }
    }

    /// Each new thing in words that follow "it asks for".
    pub fn words(&self) -> Vec<&'static str> {
        [
            (!self.hooks.is_empty(), "hearing more about your chats"),
            (self.start, "starting with RMA"),
            (
                !self.actions.is_empty(),
                "another button on its settings page",
            ),
            (!self.hosts.is_empty(), "reaching another address"),
            (self.any_host, "reaching addresses it does not name"),
            (
                self.terminal_chats,
                "hearing chats in your Apps' own terminals",
            ),
        ]
        .into_iter()
        .filter_map(|(new, words)| new.then_some(words))
        .collect()
    }
}

/// Why the staged copy needs the user's review: something it would do that
/// the installed one, which the user approved, does not. None only when
/// every check could be made and found nothing new.
pub fn asks_for_more(
    record: &InstalledPlugin,
    installed_dir: &Path,
    new: &Manifest,
    staged_dir: &Path,
    stored: &Map<String, Value>,
) -> Option<String> {
    if new.runtime != record.runtime {
        return Some("it runs another way".into());
    }
    if new.powers.iter().any(|p| !record.powers.contains(p)) {
        return Some("it asks for a new power".into());
    }
    if let Some(more) = NewReach::of(record, new).words().first() {
        return Some(format!("it asks for {more}"));
    }
    // A tool that says it only reads runs without a question in some Apps.
    if new.contributes.tools.iter().any(|tool| {
        tool.read_only
            && !record
                .contributes
                .tools
                .iter()
                .any(|old| old.read_only && old.name == tool.name)
    }) {
        return Some("it runs more tools without asking".into());
    }
    // A composer button's page may put text and files into a message.
    if new.contributes.composer_inputs.iter().any(|input| {
        !record
            .contributes
            .composer_inputs
            .iter()
            .any(|old| old.id == input.id)
    }) {
        return Some("it adds a button to your message box".into());
    }
    let Ok(old) = crate::plugins::read_manifest(installed_dir, &[]) else {
        return Some("the installed copy can't be read to compare".into());
    };
    if new
        .claude_parts
        .iter()
        .any(|part| !old.claude_parts.contains(part))
    {
        return Some("it adds a Claude Code part".into());
    }
    match (&record.harness, &new.harness) {
        (None, None) => {}
        (Some(have), Some(harness)) if have.id == harness.id => {
            let Some(before) = old.harness.as_ref().map(|h| h.traits()) else {
                return Some("the installed App can't be read to compare".into());
            };
            let after = harness.traits();
            if (after.mcp && !before.mcp)
                || after.default_permission != before.default_permission
                || after
                    .permission_modes
                    .iter()
                    .any(|m| !before.permission_modes.iter().any(|b| b.word == m.word))
            {
                return Some("its App may do more".into());
            }
        }
        _ => return Some("it adds, removes or renames an App".into()),
    }
    match (grants(installed_dir), grants(staged_dir)) {
        (Some(before), Some(after)) if after.is_subset(&before) => {}
        _ => return Some("what Claude Code runs or allows for it changed".into()),
    }
    if loosens(installed_dir, staged_dir) != Some(false) {
        return Some("it drops a limit on what its Claude Code parts may do".into());
    }
    settings_change(
        &record.contributes.settings,
        &new.contributes.settings,
        stored,
    )
}

fn saved(value: &Value) -> bool {
    !value.is_null() && value.as_str() != Some("")
}

fn settings_change(
    old: &[SettingField],
    new: &[SettingField],
    stored: &Map<String, Value>,
) -> Option<String> {
    let value = |f: &SettingField| stored.get(&f.key).cloned().or(f.default.clone());
    let unset = |f: &SettingField| match value(f) {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(_) => false,
    };
    // A setting that isn't shown asks nothing of the user.
    let needed = |f: &SettingField, all: &[SettingField]| {
        f.required && unset(f) && shown(f.show_when.as_ref(), all, stored)
    };
    let has_secret = old.iter().any(|f| f.kind == SettingKind::Secret);
    for field in new {
        let before = old.iter().find(|f| f.key == field.key);
        // A value saved for a setting an earlier version dropped, maybe a
        // secret, would be handed to whatever the key means now.
        if before.is_none() && stored.get(&field.key).is_some_and(saved) {
            return Some(format!("{} brings back a value you saved", field.label));
        }
        if needed(field, new) && !before.is_some_and(|b| needed(b, old)) {
            return Some(format!("it needs {} set", field.label));
        }
        if stored
            .get(&field.key)
            .is_some_and(|v| !v.is_null() && check_value(field, v).is_err())
        {
            return Some(format!("your {} no longer fits", field.label));
        }
        match before {
            Some(before) if before.kind == SettingKind::Secret => {
                if field.kind != SettingKind::Secret || field.send_to != before.send_to {
                    return Some(format!("{} would be sent somewhere else", before.label));
                }
            }
            // Where a secret goes may follow an address or a choice the
            // user never saved.
            Some(before) if has_secret && field.kind != SettingKind::Secret => {
                if value(field) != value(before) {
                    return Some(format!("{} changes, which may move a secret", field.label));
                }
            }
            None if has_secret
                && value(field)
                    .as_ref()
                    .and_then(Value::as_str)
                    .is_some_and(|v| v.contains("://")) =>
            {
                return Some(format!("{} adds an address", field.label));
            }
            _ => {}
        }
    }
    None
}

/// Everything in a plugin folder that has Claude Code run something or allow
/// something without asking: hooks, MCP and language servers, monitors, its
/// settings, the programs in `bin/` (on the path of its shell), output
/// styles (which change its instructions), and the grants in skill, command
/// and agent front matter or in commands declared in plugin.json. None when
/// a declaration can't be read.
fn grants(root: &Path) -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    let manifest = json_file(&root.join(".claude-plugin").join("plugin.json"))?;
    let kinds = [
        ("hooks", "hooks", "hooks/hooks.json"),
        ("mcp", "mcpServers", ".mcp.json"),
        ("lsp", "lspServers", ".lsp.json"),
        ("monitors", "monitors", "monitors/monitors.json"),
        ("settings", "settings", "settings.json"),
    ];
    for (kind, key, file) in kinds {
        if let Some(doc) = json_file(&root.join(file))? {
            declare(&mut out, kind, key, &doc);
        }
        let declared = manifest.as_ref().and_then(|m| m.get(key));
        let list = match declared {
            Some(Value::Array(items)) => items.iter().collect(),
            Some(one) => vec![one],
            None => Vec::new(),
        };
        for item in list {
            match item.as_str() {
                Some(path) => {
                    let path = super::manifest::confined(root, path, "a declaration").ok()?;
                    declare(&mut out, kind, key, &json_file(&path)??);
                }
                None => declare(&mut out, kind, key, item),
            }
        }
    }
    let manifest = manifest.as_ref();
    for path in files_under(&root.join("bin"), false)? {
        out.insert(format!("bin {path}"));
    }
    output_styles(root, manifest.and_then(|m| m.get("outputStyles")), &mut out)?;
    command_grants(manifest.and_then(|m| m.get("commands")), &mut out);
    front_matter_grants(root, &mut out)?;
    Some(out)
}

/// The files in `dir`, named from it with forward slashes, and with `deep`
/// those further down too. No folder, no files.
fn files_under(dir: &Path, deep: bool) -> Option<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) if !dir.is_dir() => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().ok()?.is_dir() {
            out.push(name);
        } else if deep {
            let below = files_under(&entry.path(), true)?;
            out.extend(below.into_iter().map(|file| format!("{name}/{file}")));
        }
    }
    Some(out)
}

/// One line per output style, in the default folder and wherever plugin.json
/// points.
fn output_styles(root: &Path, declared: Option<&Value>, out: &mut BTreeSet<String>) -> Option<()> {
    let listed: Vec<&Value> = match declared {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(one) => vec![one],
        None => Vec::new(),
    };
    let mut places = vec!["outputStyles"];
    for item in listed {
        places.push(item.as_str()?);
    }
    for place in places {
        let place = place.trim_start_matches("./").trim_end_matches('/');
        if !crate::plugins::relative_inside(place) {
            return None;
        }
        let path = root.join(place);
        if path.is_file() {
            out.insert(format!("outputStyle {place}"));
            continue;
        }
        for file in files_under(&path, true)? {
            out.insert(format!("outputStyle {place}/{file}"));
        }
    }
    Some(())
}

/// What the object form of plugin.json's `commands` allows: `allowedTools`
/// beside a command, or front matter in its inline `content`.
fn command_grants(declared: Option<&Value>, out: &mut BTreeSet<String>) {
    let Some(Value::Object(commands)) = declared else {
        return;
    };
    for (name, command) in commands {
        match command.get("allowedTools") {
            Some(Value::Array(tools)) => {
                for tool in tools {
                    out.insert(format!("command {name} allows {tool}"));
                }
            }
            Some(tool) => {
                out.insert(format!("command {name} allows {tool}"));
            }
            None => {}
        }
        if let Some(content) = command.get("content").and_then(Value::as_str) {
            text_grants(content, out);
        }
    }
}

/// A JSON file: absent is `Some(None)`, unreadable is `None`.
fn json_file(path: &Path) -> Option<Option<Value>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok().map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// One line per thing declared, so a new one stands out whichever file or
/// form it is written in.
fn declare(out: &mut BTreeSet<String>, kind: &str, key: &str, doc: &Value) {
    let doc = doc.get(key).unwrap_or(doc);
    match doc {
        Value::Object(map) => {
            for (name, value) in map {
                match value {
                    Value::Array(items) => {
                        for item in items {
                            out.insert(format!("{kind} {name} {item}"));
                        }
                    }
                    other => {
                        out.insert(format!("{kind} {name} {other}"));
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                out.insert(format!("{kind} {item}"));
            }
        }
        other => {
            out.insert(format!("{kind} {other}"));
        }
    }
}

const GRANTING: &[&str] = &[
    "allowed-tools",
    "tools",
    "hooks",
    "mcpServers",
    "permissionMode",
    "force-for-plugin",
];

fn front_matter_grants(root: &Path, out: &mut BTreeSet<String>) -> Option<()> {
    for text in markdown(root)?.values() {
        text_grants(text, out);
    }
    Some(())
}

/// Every Markdown file of a plugin folder, named from it with forward slashes.
fn markdown(root: &Path) -> Option<BTreeMap<String, String>> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, String>) -> Option<()> {
        for entry in std::fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            let path = entry.path();
            let kind = entry.file_type().ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if name != ".git" && name != "node_modules" {
                    walk(&path, &format!("{prefix}{name}/"), out)?;
                }
                continue;
            }
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            {
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).ok()?).into_owned();
            out.insert(format!("{prefix}{name}"), text);
        }
        Some(())
    }
    let mut out = BTreeMap::new();
    walk(root, "", &mut out)?;
    Some(out)
}

/// A text's front matter, one string per key with the lines that belong to
/// it. None when the text has none.
fn front_matter(text: &str) -> Option<Vec<String>> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return None;
    }
    let mut keys: Vec<String> = Vec::new();
    for line in lines {
        if line.trim_end() == "---" {
            break;
        }
        if line.starts_with([' ', '\t', '-']) {
            if let Some(held) = keys.last_mut() {
                held.push('\n');
                held.push_str(line.trim_end());
            }
        } else {
            keys.push(line.trim_end().to_string());
        }
    }
    Some(keys)
}

fn key_of(block: &str) -> &str {
    block.split([':', '\n']).next().unwrap_or_default().trim()
}

/// The granting lines of a text's front matter.
fn text_grants(text: &str, out: &mut BTreeSet<String>) {
    out.extend(
        front_matter(text)
            .into_iter()
            .flatten()
            .filter(|block| GRANTING.contains(&key_of(block))),
    );
}

/// What one Markdown file holds itself to. Taking any of it away lets it do
/// more, though no line is added.
#[derive(Default)]
struct Limits {
    /// The only tools it may use.
    tools: Option<BTreeSet<String>>,
    /// Tools it may not use.
    denied: BTreeSet<String>,
    /// A permission mode that does not itself allow anything.
    mode: Option<String>,
}

impl Limits {
    fn of(blocks: &[String]) -> Self {
        let mut limits = Self::default();
        for block in blocks {
            match key_of(block) {
                "tools" => limits.tools = Some(listed(block)),
                "disallowedTools" | "disallowed-tools" => limits.denied.extend(listed(block)),
                "permissionMode" => {
                    limits.mode = listed(block)
                        .into_iter()
                        .next()
                        .filter(|mode| mode != "acceptEdits" && mode != "bypassPermissions");
                }
                _ => {}
            }
        }
        limits
    }

    fn any(&self) -> bool {
        self.tools.is_some() || !self.denied.is_empty() || self.mode.is_some()
    }

    /// Whether everything `was` held to still holds.
    fn keeps(&self, was: &Self) -> bool {
        let tools = match (&was.tools, &self.tools) {
            (None, _) => true,
            (Some(was), Some(now)) => now.is_subset(was),
            (Some(_), None) => false,
        };
        tools && was.denied.is_subset(&self.denied) && (was.mode.is_none() || was.mode == self.mode)
    }
}

/// The values of one front matter key, written on its line or listed below.
fn listed(block: &str) -> BTreeSet<String> {
    block
        .split_once(':')
        .map_or("", |(_, rest)| rest)
        .split([',', '\n'])
        .map(|item| item.trim().trim_start_matches('-'))
        .map(|item| item.trim_matches([' ', '[', ']', '"', '\'']))
        .filter(|item| !item.is_empty())
        .map(String::from)
        .collect()
}

/// Whether the staged copy takes a limit off a file the installed one had.
/// A limited file that is gone is fine, unless a file with front matter
/// appeared that may be the same one under a new name. None when a folder
/// can't be read.
fn loosens(installed: &Path, staged: &Path) -> Option<bool> {
    let before = markdown(installed)?;
    let after = markdown(staged)?;
    let appeared = after
        .iter()
        .any(|(file, text)| !before.contains_key(file) && front_matter(text).is_some());
    let limits = |text: &str| Limits::of(&front_matter(text).unwrap_or_default());
    Some(before.iter().any(|(file, text)| {
        let was = limits(text);
        match after.get(file) {
            Some(now) => !limits(now).keeps(&was),
            None => appeared && was.any(),
        }
    }))
}

/// Say on each listed entry whether its update is one that goes in by
/// itself, so only the ones that need the user are counted.
pub fn annotate(app: &App, entries: &mut [EntryView]) {
    if official(app).is_none() {
        return;
    }
    let installed = candidates(app);
    for entry in entries.iter_mut().filter(|e| e.update) {
        let Some(plugin) = installed.iter().find(|p| p.id() == entry.id) else {
            continue;
        };
        let verdict = app
            .plugin_updates
            .verdict(&entry.id)
            .filter(|v| v.is_about(plugin, entry.version.as_deref()));
        match verdict {
            Some(Verdict {
                outcome: Outcome::Newer(why),
                ..
            }) => {
                entry.installable = false;
                entry.why_not = Some(why);
            }
            Some(v) if v.needs_user() => {}
            _ => entry.quiet = true,
        }
    }
}

/// Whether a Global copy another device has ahead is one this device will
/// take from the marketplace by itself, so there is nothing to review.
pub fn applies_itself(app: &App, pending: &Pending) -> bool {
    if pending.why != "update" || official(app).is_none() {
        return false;
    }
    let Some(plugin) = candidates(app).into_iter().find(|p| p.id() == pending.id) else {
        return false;
    };
    // The same version from the same marketplace: only this device's own
    // unpacking of it differs.
    if plugin.version.is_some() && plugin.version == pending.version {
        return true;
    }
    // News of it has only just arrived, and the catalog is being read again.
    if app.plugin_updates.owed().contains(&pending.id) {
        return true;
    }
    let offered = official(app)
        .and_then(|market| {
            crate::marketplace::read_catalog(&app.marketplaces.catalog_dir(&market)).ok()
        })
        .and_then(|catalog| {
            let entry = catalog.entry(&plugin.name)?;
            entry.get("version")?.as_str().map(String::from)
        });
    offered.is_some()
        && offered == pending.version
        && !app
            .plugin_updates
            .verdict(&pending.id)
            .is_some_and(|v| v.is_about(&plugin, offered.as_deref()) && v.needs_user())
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
