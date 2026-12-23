//! Plugins from OpenRemote's own marketplace keep themselves up to date, in
//! the daemon, so it works with no console open.
//!
//! A new version goes in by itself only when it asks for nothing new: the
//! staged folder is read against the install record the user approved
//! (`asks_for_more`). Anything else waits for the user's review, as every
//! other plugin's update does. Third-party marketplaces, direct installs and
//! project copies are never touched, and nothing is replaced while it is in
//! use.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::Duration;

use openremote_core::{
    InstalledPlugin, MarketplaceRecord, MarketplaceSource, PluginScope, PluginSource,
    SessionStatus, SettingField, SettingKind,
};
use serde_json::{Map, Value};

use super::global::Pending;
use super::manifest::check_value;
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
}

#[derive(Clone, Debug)]
struct Verdict {
    /// What was looked at: the catalog entry, what it points at and the
    /// installed copy. A change to any of them is looked at afresh.
    key: String,
    /// The offered version and the installed record it was judged against,
    /// which is all a catalog listing knows.
    version: Option<String>,
    updated_at: i64,
    outcome: Outcome,
}

#[derive(Default)]
pub struct AutoUpdates {
    config: RwLock<Config>,
    verdicts: StdMutex<HashMap<String, Verdict>>,
    /// Held while a plugin's folder is placed or removed, so an update and
    /// the user's own install or removal never cross.
    pub(crate) placing: tokio::sync::Mutex<()>,
    checking: tokio::sync::Mutex<()>,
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
    tokio::spawn(async move {
        tokio::time::sleep(first).await;
        let mut refreshed: Option<tokio::time::Instant> = None;
        loop {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let config = app.plugin_updates.config();
            let mut retry = false;
            if refreshed.is_none_or(|at| at.elapsed() >= config.every) {
                if refresh(&app).await {
                    refreshed = Some(tokio::time::Instant::now());
                } else {
                    retry = true;
                }
            }
            retry |= check(&app).await.retry;
            drop(app);
            tokio::time::sleep(if retry { config.retry } else { config.every }).await;
        }
    });
}

/// OpenRemote's marketplace, when it is on and comes from where it should.
fn official(app: &App) -> Option<MarketplaceRecord> {
    let source = app.plugin_updates.config().official;
    lock_recovering(&app.store)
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
            "{entry}|{:?}|{}|{folder:?}",
            market.heads.get(&plugin.name),
            plugin.updated_at
        );
        if app
            .plugin_updates
            .verdict(&id)
            .is_some_and(|v| v.key == key)
        {
            continue;
        }
        let judged = |outcome| Verdict {
            key: key.clone(),
            version: view.version.clone(),
            updated_at: plugin.updated_at,
            outcome,
        };
        match apply(app, &plugin).await {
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
                round.retry = true;
            }
            Applied::Failed(why) => {
                eprintln!("plugin {id}: its update failed, the installed copy stays: {why}");
                round.retry = true;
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
/// the plugin is at rest.
async fn apply(app: &Arc<App>, plugin: &InstalledPlugin) -> Applied {
    let old = crate::plugins::plugin_dir(&app.data_dir, &plugin.marketplace, &plugin.name);
    // Nothing is fetched for a plugin that could not take it now.
    if let Some(why) = in_use(app, plugin, &old).await {
        return Applied::InUse(why);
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
    let stored = app.plugin_runtime.settings.load(&plugin.id());
    if let Some(why) = asks_for_more(plugin, &old, &staged.manifest, staged.root(), &stored) {
        return keep(staged, Applied::Kept(Outcome::Review, why));
    }

    let _placing = app.plugin_updates.placing.lock().await;
    let id = plugin.id();
    let unchanged = lock_recovering(&app.store)
        .installed_plugin(&id)
        .is_ok_and(|now| now.updated_at == plugin.updated_at && now.resolved == plugin.resolved);
    if !unchanged || official(app).is_none() {
        return keep(
            staged,
            Applied::InUse("it or its marketplace changed meanwhile".into()),
        );
    }
    // Calls into it are held off from here until the new copy is in place.
    let Some(_claim) = app.plugin_runtime.claim(&id) else {
        return keep(staged, Applied::InUse("a call to it is running".into()));
    };
    if let Some(why) = in_use(app, plugin, &old).await {
        return keep(staged, Applied::InUse(why));
    }
    // The account hears of it from the first device that has this version.
    let announce = !lock_recovering(&app.store)
        .global_plugin(&id)
        .is_some_and(|r| !r.removed && r.version == staged.manifest.version);
    let version = staged.manifest.version.clone();
    match super::install::place(app, staged, plugin.scope, None, announce).await {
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
    if new
        .contributes
        .hooks
        .iter()
        .any(|h| !record.contributes.hooks.contains(h))
    {
        return Some("it hears about more of your chats".into());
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
    settings_change(
        &record.contributes.settings,
        &new.contributes.settings,
        stored,
    )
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
    let has_secret = old.iter().any(|f| f.kind == SettingKind::Secret);
    for field in new {
        let before = old.iter().find(|f| f.key == field.key);
        if field.required && unset(field) && !before.is_some_and(|b| b.required && unset(b)) {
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
/// settings, and the grants in skill, command and agent front matter. None
/// when a declaration can't be read.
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
    front_matter_grants(root, &mut out)?;
    Some(out)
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
];

fn front_matter_grants(dir: &Path, out: &mut BTreeSet<String>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        let name = entry.file_name();
        if kind.is_dir() {
            if name != ".git" && name != "node_modules" {
                front_matter_grants(&path, out)?;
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
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        if lines.next().map(str::trim_end) != Some("---") {
            continue;
        }
        let mut held: Option<String> = None;
        for line in lines {
            let done = line.trim_end() == "---";
            let continues = line.starts_with([' ', '\t', '-']) && !done;
            if continues {
                if let Some(held) = &mut held {
                    held.push('\n');
                    held.push_str(line.trim_end());
                }
                continue;
            }
            out.extend(held.take());
            if done {
                break;
            }
            let key = line.split(':').next().unwrap_or_default().trim();
            if GRANTING.contains(&key) {
                held = Some(line.trim_end().to_string());
            }
        }
        out.extend(held);
    }
    Some(())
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
            .filter(|v| v.updated_at == plugin.updated_at && v.version == entry.version);
        match verdict.map(|v| v.outcome) {
            Some(Outcome::Review) => {}
            Some(Outcome::Newer(why)) => {
                entry.installable = false;
                entry.why_not = Some(why);
            }
            Some(Outcome::Same) | None => entry.quiet = true,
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
        && app
            .plugin_updates
            .verdict(&pending.id)
            .is_none_or(|v| v.outcome == Outcome::Same)
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
