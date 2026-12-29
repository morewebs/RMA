//! Chats that began in another App. Reading one changes nothing in the App's
//! own files; going on with one is `continued`.
mod continued;
mod convert;
mod holder;
mod provider;
mod said;
mod settings;
mod tail;

pub(crate) use continued::{Dated, Open};
use notify::{RecursiveMode, Watcher};
pub(crate) use provider::NativeHistoryQuery;
use provider::{
    AppKind, Entry, Item, LogFile, MAX_LINE, Source, canonical_existing_prefix, cursor,
    file_identity, item, local_path, open_source_file, unpack,
};
pub(crate) use said::Log;
use serde::{Deserialize, Serialize};
pub(crate) use settings::Settings;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, watch};

const RECONCILE: Duration = Duration::from_secs(30);
const DEBOUNCE: Duration = Duration::from_millis(80);
const MAX_DIRTY: usize = 1024;
const HISTORY_PAGE: usize = 64;
/// A page reads on until it has this much to show: most of a long log's
/// records are the App's own bookkeeping.
const HISTORY_STEPS: usize = 60;
const HISTORY_READS: usize = 40;
/// A record with a picture in it is one long line.
const MAX_HISTORY_LINE: usize = 32 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 512 * 1024 * 1024;

/// A compressed log's path, its revision, and its unpacked bytes.
type UnpackedLog = (PathBuf, String, Arc<[u8]>);

pub(crate) struct NativeChats {
    config_path: PathBuf,
    sources: BTreeMap<String, Source>,
    state: Mutex<State>,
    epoch: String,
    changed: watch::Sender<u64>,
    kick: Arc<Notify>,
    reads: Arc<tokio::sync::Semaphore>,
    links_path: PathBuf,
    links: Mutex<continued::Links>,
    /// The chats that were told since this start that nothing says whether
    /// another App has them.
    doubted: Mutex<BTreeSet<openremote_core::SessionId>>,
    /// What the chats ran with, as far as their logs were read for it.
    settings: Mutex<BTreeMap<String, settings::Known>>,
    /// The compressed log read last, unpacked: its next page is likely next.
    unpacked: Mutex<Option<UnpackedLog>>,
}

#[derive(Default)]
struct WatchChanges {
    paths: BTreeSet<PathBuf>,
    rescan: bool,
}

#[derive(Default)]
struct State {
    enabled: BTreeSet<String>,
    entries: BTreeMap<String, Entry>,
    stale: BTreeSet<String>,
    seen: BTreeSet<String>,
    config_rev: u64,
    revision: u64,
}

#[derive(Default, Deserialize)]
pub(crate) struct CatalogQuery {
    q: Option<String>,
    app: Option<String>,
    archived: Option<bool>,
    all: Option<bool>,
    limit: Option<usize>,
    cursor: Option<String>,
    /// All of it at once, for the daemon itself.
    #[serde(skip)]
    whole: bool,
}

#[derive(Serialize)]
pub(crate) struct CatalogPage {
    epoch: String,
    pub revision: u64,
    sources: Vec<SourceView>,
    pub rows: Vec<CatalogRow>,
    total: usize,
    next: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct CatalogRow {
    #[serde(flatten)]
    entry: Entry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rma_session_id: Option<openremote_core::SessionId>,
    /// This log is a chat RMA itself runs here, so it is on the list already.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    managed: bool,
}

#[derive(Serialize)]
struct SourceView {
    id: String,
    app: AppKind,
    label: Option<String>,
    available: bool,
    supported: bool,
    enabled: bool,
    status: &'static str,
}

#[derive(Debug)]
pub(crate) enum ReadError {
    NotFound,
    Changed,
    Unavailable,
    Invalid,
}

#[derive(Serialize)]
pub(crate) struct HistoryPage {
    /// The page's records in short. What `from` adds is in `events` alone.
    items: Vec<Item>,
    /// The same records as RMA's own events. The console numbers the turns.
    events: Vec<serde_json::Value>,
    before: Option<String>,
    next: String,
    more: bool,
    gaps: usize,
}

impl NativeChats {
    pub fn machine(data: &Path) -> Arc<Self> {
        let mut sources = Vec::new();
        let default_codex = std::env::var_os("CODEX_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| openremote_harness::paths::home_dir().map(|home| home.join(".codex")));
        if let Some(path) = default_codex {
            sources.push(Source::new(AppKind::Codex, path, None));
        }
        if let Some(path) = openremote_claude::conversations::config_dir() {
            sources.push(Source::new(AppKind::Claude, path, None));
        }
        for (app, home, id, label) in crate::app_accounts::histories(data) {
            if let Some(kind) = AppKind::of(&app) {
                sources.push(Source::new(kind, home, Some((id, label))));
            }
        }
        Self::open(data, sources)
    }

    fn open(data: &Path, sources: Vec<Source>) -> Arc<Self> {
        let config_path = data.join("native-chat-sources.json");
        let enabled = std::fs::read(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let links_path = data.join("continued-chats.json");
        let links = std::fs::read(&links_path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let (changed, _) = watch::channel(0);
        Arc::new(Self {
            config_path,
            sources: sources
                .into_iter()
                .map(|source| (source.id.clone(), source))
                .collect(),
            state: Mutex::new(State {
                enabled,
                ..State::default()
            }),
            epoch: uuid::Uuid::new_v4().simple().to_string(),
            changed,
            kick: Arc::new(Notify::new()),
            reads: Arc::new(tokio::sync::Semaphore::new(4)),
            links_path,
            links: Mutex::new(links),
            doubted: Mutex::default(),
            settings: Mutex::default(),
            unpacked: Mutex::new(None),
        })
    }

    pub fn start(self: &Arc<Self>) {
        let owner = Arc::downgrade(self);
        let kick = self.kick.clone();
        tokio::spawn(async move {
            let changed = kick.clone();
            let dirty = Arc::new(Mutex::new(WatchChanges::default()));
            let reported = dirty.clone();
            let mut watcher =
                notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                    let mut pending = reported.lock().unwrap_or_else(|err| err.into_inner());
                    match event {
                        Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => return,
                        Ok(event)
                            if !event.need_rescan()
                                && pending.paths.len().saturating_add(event.paths.len())
                                    <= MAX_DIRTY =>
                        {
                            pending.paths.extend(event.paths);
                        }
                        _ => pending.rescan = true,
                    }
                    changed.notify_one();
                })
                .ok();
            let mut watched = BTreeMap::new();
            let mut full = true;
            let mut full_due = tokio::time::Instant::now();
            loop {
                let Some(catalog) = owner.upgrade() else {
                    return;
                };
                let changes =
                    std::mem::take(&mut *dirty.lock().unwrap_or_else(|err| err.into_inner()));
                let worker = tokio::task::spawn_blocking(move || {
                    catalog.watch_paths(&mut watcher, &mut watched);
                    let paths = (!full && !changes.rescan).then(|| {
                        changes
                            .paths
                            .iter()
                            .filter(|path| local_path(path))
                            .map(|path| canonical_existing_prefix(path))
                            .collect::<BTreeSet<_>>()
                    });
                    catalog.refresh(paths.as_ref());
                    (watcher, watched)
                });
                let Ok(result) = worker.await else {
                    return;
                };
                (watcher, watched) = result;
                if full {
                    full_due = tokio::time::Instant::now() + RECONCILE;
                }
                full = tokio::time::timeout_at(full_due, kick.notified())
                    .await
                    .is_err();
                if !full {
                    tokio::time::sleep(DEBOUNCE).await;
                    full = tokio::time::Instant::now() >= full_due;
                }
            }
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    fn publish(&self, state: &mut State) {
        state.revision += 1;
        self.changed.send_replace(state.revision);
    }

    pub fn configure(&self, ids: &[String], enabled: bool) -> Result<(), ReadError> {
        if ids.is_empty()
            || ids.len() > self.sources.len()
            || ids.iter().any(|id| {
                self.sources
                    .get(id)
                    .is_none_or(|source| enabled && !local_path(&source.root))
            })
        {
            return Err(ReadError::Invalid);
        }
        let mut state = self.state();
        let mut updated = state.enabled.clone();
        for id in ids {
            if enabled {
                updated.insert(id.clone());
            } else {
                updated.remove(id);
            }
        }
        if updated != state.enabled {
            let bytes = serde_json::to_vec(&updated).map_err(|_| ReadError::Unavailable)?;
            openremote_core::fsx::write_private(&self.config_path, &bytes)
                .map_err(|_| ReadError::Unavailable)?;
            state.enabled = updated;
            state.config_rev += 1;
            for id in ids {
                state.seen.remove(id);
                state.stale.remove(id);
            }
            if !enabled {
                state.entries.retain(|_, row| !ids.contains(&row.source_id));
            }
            self.publish(&mut state);
            self.kick.notify_one();
        }
        Ok(())
    }

    fn refresh(&self, dirty: Option<&BTreeSet<PathBuf>>) {
        let (enabled, config_rev, before) = {
            let state = self.state();
            (
                state.enabled.clone(),
                state.config_rev,
                state.entries.clone(),
            )
        };
        let mut entries = BTreeMap::new();
        let mut stale = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for id in &enabled {
            let Some(source) = self.sources.get(id) else {
                continue;
            };
            seen.insert(id.clone());
            let (scan, complete) = source.scan(&before, dirty);
            if !complete {
                stale.insert(id.clone());
                entries.extend(
                    before
                        .iter()
                        .filter(|(_, entry)| entry.source_id == *id)
                        .map(|(id, entry)| (id.clone(), entry.clone())),
                );
            }
            entries.extend(scan);
        }
        let mut state = self.state();
        if state.config_rev != config_rev {
            return;
        }
        if state.entries != entries || state.stale != stale || state.seen != seen {
            state.entries = entries;
            state.stale = stale;
            state.seen = seen;
            self.publish(&mut state);
        }
    }

    fn watch_paths(
        &self,
        watcher: &mut Option<notify::RecommendedWatcher>,
        watched: &mut BTreeMap<PathBuf, RecursiveMode>,
    ) {
        let Some(watcher) = watcher.as_mut() else {
            return;
        };
        let enabled = self.state().enabled.clone();
        let mut wanted = BTreeMap::new();
        for source in self.sources.values().filter(|s| enabled.contains(&s.id)) {
            if !local_path(&source.root) {
                continue;
            }
            if source.root.canonicalize().ok().as_ref() != Some(&source.root) {
                if source.root.exists() {
                    continue;
                }
                if let Some(parent) = source.root.ancestors().skip(1).find(|path| path.is_dir()) {
                    wanted.insert(parent.to_path_buf(), RecursiveMode::NonRecursive);
                }
                continue;
            }
            wanted.insert(source.root.clone(), RecursiveMode::NonRecursive);
            for (path, _, _) in source.log_roots() {
                if local_path(&path)
                    && path.canonicalize().ok().as_ref() == Some(&path)
                    && path.is_dir()
                {
                    wanted.insert(path, RecursiveMode::Recursive);
                }
            }
        }
        watched.retain(|path, mode| {
            if wanted.get(path) == Some(mode) && path.is_dir() {
                true
            } else {
                let _ = watcher.unwatch(path);
                false
            }
        });
        for (path, mode) in wanted {
            if !watched.contains_key(&path) && watcher.watch(&path, mode).is_ok() {
                watched.insert(path, mode);
            }
        }
    }

    pub fn snapshot(&self, query: &CatalogQuery) -> Result<CatalogPage, ReadError> {
        let state = self.state();
        let revision = state.revision;
        let prefix = format!("{}:{revision}:", self.epoch);
        let start = match &query.cursor {
            None => 0,
            Some(raw) => raw
                .strip_prefix(&prefix)
                .and_then(|n| n.parse::<usize>().ok())
                .ok_or(ReadError::Changed)?,
        };
        let text = query.q.as_deref().unwrap_or_default().trim().to_lowercase();
        let mut entries = state
            .entries
            .values()
            .filter(|entry| {
                (query.all == Some(true) || entry.archived == query.archived.unwrap_or(false))
                    && query
                        .app
                        .as_deref()
                        .is_none_or(|app| entry.app.key() == app)
                    && (text.is_empty()
                        || entry.title.to_lowercase().contains(&text)
                        || entry
                            .cwd
                            .as_ref()
                            .is_some_and(|cwd| cwd.to_lowercase().contains(&text)))
            })
            .collect::<Vec<_>>();
        entries.sort_unstable_by(|a, b| (b.updated_at, &a.id).cmp(&(a.updated_at, &b.id)));
        let total = entries.len();
        let rows = entries
            .into_iter()
            .skip(start)
            .take(if query.whole {
                usize::MAX
            } else {
                query.limit.unwrap_or(60).clamp(1, 500)
            })
            .cloned()
            .map(|entry| CatalogRow {
                entry,
                rma_session_id: None,
                managed: false,
            })
            .collect::<Vec<_>>();
        let next = start.saturating_add(rows.len());
        let sources = self
            .sources
            .values()
            .map(|source| {
                let supported = local_path(&source.root);
                let enabled = supported && state.enabled.contains(&source.id);
                SourceView {
                    id: source.id.clone(),
                    app: source.app,
                    label: source.account.as_ref().map(|(_, label)| label.clone()),
                    available: supported
                        && source
                            .log_roots()
                            .iter()
                            .any(|(path, _, _)| local_path(path) && path.is_dir()),
                    supported,
                    enabled,
                    status: if !enabled {
                        "off"
                    } else if state.stale.contains(&source.id) && !source.root.exists() {
                        "waiting"
                    } else if state.stale.contains(&source.id) {
                        "unavailable"
                    } else if state.seen.contains(&source.id) {
                        "ready"
                    } else {
                        "indexing"
                    },
                }
            })
            .collect();
        Ok(CatalogPage {
            epoch: self.epoch.clone(),
            revision,
            sources,
            rows,
            total,
            next: (next < total).then(|| format!("{prefix}{next}")),
        })
    }

    /// Marks the logs of conversations RMA's chats have left: cleared, rewound,
    /// or carried to another App. Only a log RMA started is looked for.
    pub fn link_past(
        &self,
        page: &mut CatalogPage,
        chats: &[openremote_core::SessionId],
        ledger: &crate::ledger::Ledger,
    ) {
        for row in &mut page.rows {
            if row.entry.by_rma && !row.managed {
                row.managed = ledger.had(chats, &row.entry.native_id);
            }
        }
    }

    /// Codex's own chats with these names, for tests that only read titles.
    #[cfg(test)]
    pub fn of_codex(data: &Path, home: &Path, named: &[(&str, &str)]) -> Arc<Self> {
        let day = home.join("sessions").join("2026").join("01").join("01");
        std::fs::create_dir_all(&day).unwrap();
        let mut index = String::new();
        for (chat, name) in named {
            let meta = serde_json::json!({"type":"session_meta","payload":{"id":chat}});
            let log = day.join(format!("rollout-2026-01-01T00-00-00-{chat}.jsonl"));
            std::fs::write(log, format!("{meta}\n")).unwrap();
            let line = serde_json::json!({"id":chat,"thread_name":name});
            index.push_str(&format!("{line}\n"));
        }
        std::fs::write(home.join("session_index.jsonl"), index).unwrap();
        let source = Source::new(AppKind::Codex, home.to_path_buf(), None);
        let chats = Self::open(data, vec![source.clone()]);
        chats.configure(&[source.id], true).unwrap();
        chats.refresh(None);
        chats
    }

    /// The titles Apps gave their own conversations, by App and conversation.
    pub fn app_titles(&self) -> BTreeMap<(String, String), String> {
        self.state()
            .entries
            .values()
            .filter(|entry| entry.titled && !entry.conflict)
            .map(|entry| {
                let of = (entry.app.key().to_string(), entry.native_id.clone());
                (of, entry.title.clone())
            })
            .collect()
    }

    pub fn link_managed(&self, page: &mut CatalogPage, store: &openremote_core::Store) {
        let sessions = store
            .sessions()
            .into_iter()
            .filter(|s| store.executes_here(s) && !self.copy_pending(s))
            .collect::<Vec<_>>();
        let own = sessions
            .iter()
            .filter_map(|s| Some((s.harness.as_str(), s.harness_session_ref.as_deref()?)))
            .collect::<BTreeSet<_>>();
        for row in &mut page.rows {
            row.managed = own.contains(&(row.entry.app.key(), row.entry.native_id.as_str()));
        }
        let matches = sessions
            .iter()
            .filter_map(|s| {
                Some((
                    (
                        s.app_account_id.as_deref()?,
                        s.harness_session_ref.as_deref()?,
                    ),
                    s,
                ))
            })
            .fold(BTreeMap::new(), |mut m, (key, session)| {
                m.entry(key)
                    .and_modify(|value| *value = None)
                    .or_insert(Some(session));
                m
            });
        for row in &mut page.rows {
            let entry = &row.entry;
            if entry.conflict {
                continue;
            }
            let Some((id, _)) = self
                .sources
                .get(&entry.source_id)
                .and_then(|s| s.account.as_ref())
            else {
                continue;
            };
            if let Some(session) = matches
                .get(&(id.as_str(), entry.native_id.as_str()))
                .and_then(Option::as_ref)
                .filter(|session| session.harness == entry.app.key())
            {
                row.rma_session_id = Some(session.id);
            }
        }
    }

    pub async fn read_history(
        self: &Arc<Self>,
        id: String,
        query: NativeHistoryQuery,
    ) -> Result<HistoryPage, ReadError> {
        self.reading(move |catalog| catalog.history(&id, query))
            .await
    }

    /// Reads files off the async threads, a few at a time.
    pub async fn reading<T: Send + 'static>(
        self: &Arc<Self>,
        read: impl FnOnce(&Self) -> Result<T, ReadError> + Send + 'static,
    ) -> Result<T, ReadError> {
        let permit = self
            .reads
            .clone()
            .try_acquire_owned()
            .map_err(|_| ReadError::Unavailable)?;
        let catalog = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            read(&catalog)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }

    /// The file of this row, or an error when another one is in its place.
    fn open_file(&self, entry: &Entry) -> Result<std::fs::File, ReadError> {
        let source = self
            .sources
            .get(&entry.source_id)
            .ok_or(ReadError::NotFound)?;
        let file =
            open_source_file(&source.root, &entry.path).map_err(|_| ReadError::Unavailable)?;
        let metadata = file.metadata().map_err(|_| ReadError::Unavailable)?;
        if file_identity(&file, &metadata) != entry.file_id {
            return Err(ReadError::Changed);
        }
        if metadata.len() > MAX_LOG_BYTES {
            return Err(ReadError::Unavailable);
        }
        Ok(file)
    }

    fn open_log(&self, entry: &Entry) -> Result<LogFile, ReadError> {
        let file = self.open_file(entry)?;
        if !entry.packed {
            return Ok(LogFile::Plain(file));
        }
        let mut last = self.unpacked.lock().unwrap_or_else(|err| err.into_inner());
        if let Some((_, _, bytes)) = last
            .as_ref()
            .filter(|(path, generation, _)| *path == entry.path && *generation == entry.generation)
        {
            return Ok(LogFile::Packed(std::io::Cursor::new(Arc::clone(bytes))));
        }
        let bytes = unpack(file, MAX_LOG_BYTES).map_err(|_| ReadError::Unavailable)?;
        if bytes.len() as u64 >= MAX_LOG_BYTES {
            return Err(ReadError::Unavailable);
        }
        let bytes: Arc<[u8]> = bytes.into();
        *last = Some((
            entry.path.clone(),
            entry.generation.clone(),
            Arc::clone(&bytes),
        ));
        Ok(LogFile::Packed(std::io::Cursor::new(bytes)))
    }

    fn history(&self, id: &str, query: NativeHistoryQuery) -> Result<HistoryPage, ReadError> {
        let given = [
            query.before.is_some(),
            query.after.is_some(),
            query.from.is_some(),
        ];
        if given.into_iter().filter(|given| *given).count() > 1 {
            return Err(ReadError::Invalid);
        }
        let entry = self
            .state()
            .entries
            .get(id)
            .cloned()
            .ok_or(ReadError::NotFound)?;
        if entry.conflict {
            return Err(ReadError::Changed);
        }
        let mut file = self.open_log(&entry)?;
        let offset = if let Some(raw) = query.before.as_ref().or(query.after.as_ref()) {
            let Some((generation, tail)) = raw.split_once(':') else {
                return Err(ReadError::Invalid);
            };
            let Some((offset, _)) = tail.split_once(':') else {
                return Err(ReadError::Invalid);
            };
            let offset = offset.parse().map_err(|_| ReadError::Invalid)?;
            if generation != entry.generation
                || cursor(&mut file, generation, offset).ok().as_ref() != Some(raw)
            {
                return Err(ReadError::Changed);
            }
            Some(offset)
        } else {
            None
        };
        let unavailable = |_| ReadError::Unavailable;
        if let Some(from) = query.from {
            if !tail::starts_at(&mut file, from).is_ok_and(|starts| starts) {
                return Err(ReadError::Changed);
            }
        }
        let mut page = if query.after.is_some() {
            tail::after(
                &mut file,
                offset.unwrap_or_default(),
                HISTORY_PAGE,
                MAX_HISTORY_LINE,
            )
        } else {
            let before = offset.or(query.from);
            tail::latest(&mut file, before, HISTORY_PAGE, MAX_HISTORY_LINE)
        }
        .map_err(unavailable)?;
        let mut events =
            continued::page_events(entry.app, &mut file, &page.records).map_err(unavailable)?;
        for _ in 0..HISTORY_READS {
            if events.len() >= HISTORY_STEPS || query.after.is_some() || query.from.is_some() {
                break;
            }
            let Some(before) = page.before else {
                break;
            };
            let older = tail::latest(&mut file, Some(before), HISTORY_PAGE, MAX_HISTORY_LINE)
                .map_err(unavailable)?;
            let mut shown = continued::page_events(entry.app, &mut file, &older.records)
                .map_err(unavailable)?;
            shown.append(&mut events);
            events = shown;
            let mut records = older.records;
            records.append(&mut page.records);
            page.records = records;
            page.before = older.before;
        }
        // From a record to the end, a piece at a time: a log can be far larger
        // than what it shows.
        let mut unread = 0;
        if let Some(from) = query.from {
            page.next = from;
            page.more = true;
            while page.more {
                let rest = tail::after(&mut file, page.next, HISTORY_PAGE, MAX_HISTORY_LINE)
                    .map_err(unavailable)?;
                events.extend(
                    continued::page_events(entry.app, &mut file, &rest.records)
                        .map_err(unavailable)?,
                );
                unread += rest.records.iter().filter(|r| r.value.is_none()).count();
                page.next = rest.next;
                page.more = rest.more && !rest.records.is_empty();
            }
        }
        let make_cursor = |file: &mut LogFile, offset| {
            cursor(file, &entry.generation, offset).map_err(|_| ReadError::Changed)
        };
        let before = page
            .before
            .map(|offset| make_cursor(&mut file, offset))
            .transpose()?;
        let next = make_cursor(&mut file, page.next)?;
        let gaps = page
            .records
            .iter()
            .filter(|record| record.value.is_none())
            .count()
            + unread;
        let items = page
            .records
            .into_iter()
            .filter_map(|record| item(entry.app, record.offset, record.value.as_ref()?))
            .collect();
        if !self.state().enabled.contains(&entry.source_id) {
            return Err(ReadError::NotFound);
        }
        Ok(HistoryPage {
            items,
            events,
            before,
            next,
            more: page.more,
            gaps,
        })
    }
}

#[cfg(test)]
mod tests;
