use super::tail;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Metadata};
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What RMA calls itself to an App, which the App notes in its log.
pub(super) const RMA_IN_CLAUDE: &str = "openremote-rs";
const RMA_IN_CODEX: [&str; 2] = ["openremote", "RMA"];
const META_LINES: usize = 32;
/// How far back a turn's start or end is looked for.
const TURN_LINES: usize = 64;
/// How far back a title is looked for: Claude Code writes it down again as it
/// goes, with its other bookkeeping after it.
const TITLE_LINES: usize = 64;
/// Where Codex keeps the names of its threads, one line for each naming.
const CODEX_NAMES: &str = "session_index.jsonl";
/// The newest names come last, so a longer file is read from its end.
const CODEX_NAMES_MAX: u64 = 8 * 1024 * 1024;
/// A log untouched for longer than this is history, whatever its last line says.
pub(super) const RUNNING_FOR: Duration = Duration::from_secs(10 * 60);
pub(super) const MAX_LINE: usize = 128 * 1024;
const MAX_TEXT: usize = 64 * 1024;
const PACKED: &str = ".zst";
/// How much of a compressed log is unpacked to list it.
const PACKED_HEAD: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum AppKind {
    Codex,
    Claude,
}

impl AppKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }

    /// The App whose logs these are, for the Apps whose logs can be read.
    pub fn of(app_id: &str) -> Option<Self> {
        [Self::Codex, Self::Claude]
            .into_iter()
            .find(|kind| kind.key() == app_id)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Source {
    pub id: String,
    pub app: AppKind,
    pub root: PathBuf,
    pub account: Option<(String, String)>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(super) struct Entry {
    pub id: String,
    pub source_id: String,
    pub app: AppKind,
    pub title: String,
    pub cwd: Option<String>,
    pub updated_at: u64,
    /// When the App began the log. None where the file system keeps no such
    /// time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<u64>,
    pub archived: bool,
    pub conflict: bool,
    pub generation: String,
    /// The log's last turn has begun and not ended. An App that was closed
    /// mid-turn never says so: a reader weighs this against `updated_at`.
    pub running: bool,
    /// RMA started this chat, whether or not it still has it.
    #[serde(skip)]
    pub by_rma: bool,
    /// `title` is the App's own, not the start of the first message.
    #[serde(skip)]
    pub titled: bool,
    /// What the log alone calls the chat, for when Codex's names change.
    #[serde(skip)]
    log_title: String,
    #[serde(skip)]
    pub native_id: String,
    /// Codex compresses logs it is done with.
    #[serde(skip)]
    pub packed: bool,
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    pub modified: Option<SystemTime>,
    #[serde(skip)]
    pub size: u64,
    #[serde(skip)]
    pub file_id: String,
}

#[derive(Serialize)]
pub(super) struct Item {
    pub id: u64,
    pub role: &'static str,
    pub text: String,
    pub limited: bool,
}

#[derive(Deserialize)]
pub(crate) struct NativeHistoryQuery {
    pub before: Option<String>,
    pub after: Option<String>,
    /// Everything from the record at this offset on, and a page ahead of it.
    #[serde(default)]
    pub from: Option<u64>,
}

pub(super) fn stable_id(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    let hash = hash.finalize();
    hash[..16].iter().map(|n| format!("{n:02x}")).collect()
}

pub(super) fn canonical_existing_prefix(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for parent in absolute.ancestors() {
        let Ok(canonical) = parent.canonicalize() else {
            continue;
        };
        let Ok(suffix) = absolute.strip_prefix(parent) else {
            continue;
        };
        return if suffix.as_os_str().is_empty() {
            canonical
        } else {
            canonical.join(suffix)
        };
    }
    absolute
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |v| v.as_millis() as u64)
}

impl Source {
    pub fn new(app: AppKind, root: PathBuf, account: Option<(String, String)>) -> Self {
        let root = std::path::absolute(&root).unwrap_or(root);
        let root = if local_path(&root) {
            canonical_existing_prefix(&root)
        } else {
            root
        };
        let canonical = root.to_string_lossy();
        let name = if cfg!(windows) {
            canonical.trim_start_matches(r"\\?\").to_lowercase()
        } else {
            canonical.into_owned()
        };
        Self {
            id: stable_id(&[app.key(), &name]),
            app,
            root,
            account,
        }
    }

    pub fn log_roots(&self) -> Vec<(PathBuf, bool, usize)> {
        match self.app {
            AppKind::Codex => vec![
                (self.root.join("sessions"), false, 3),
                (self.root.join("archived_sessions"), true, 3),
            ],
            AppKind::Claude => vec![(self.root.join("projects"), false, 1)],
        }
    }

    pub fn scan(
        &self,
        previous: &BTreeMap<String, Entry>,
        dirty: Option<&BTreeSet<PathBuf>>,
    ) -> (BTreeMap<String, Entry>, bool) {
        let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
        let mut complete =
            local_path(&self.root) && self.root.canonicalize().ok().as_ref() == Some(&self.root);
        if !complete {
            return (entries, false);
        }
        let known: BTreeMap<_, _> = previous
            .values()
            .filter(|entry| entry.source_id == self.id)
            .map(|entry| (&entry.path, entry))
            .collect();
        for (base, archived, depth) in self.log_roots() {
            match fs::symlink_metadata(&base) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    complete &= !known.keys().any(|path| path.starts_with(&base));
                    continue;
                }
                Err(_) => {
                    complete = false;
                    continue;
                }
                Ok(_) => {}
            }
            complete &= walk(&base, depth, &mut |path, metadata| {
                let Some(native_id) = self.native_id(&path) else {
                    return true;
                };
                let prior = known.get(&path).copied();
                let read = if let Some(entry) = prior.filter(|entry| {
                    // A compressed log is written once.
                    (entry.packed
                        || dirty.is_some_and(|paths| {
                            !path.ancestors().any(|ancestor| paths.contains(ancestor))
                        }))
                        && entry.size == metadata.len()
                        && entry.modified.is_some()
                        && entry.modified == metadata.modified().ok()
                }) {
                    Ok(Some(entry.clone()))
                } else {
                    self.entry(path, native_id, archived, prior)
                };
                match read {
                    Ok(Some(mut entry)) => {
                        entry.conflict = false;
                        if let Some(existing) = entries.get(&entry.id) {
                            let compatible = existing.packed != entry.packed
                                || matches!(compatible_copies(self, existing, &entry), Ok(true));
                            let conflict = !compatible || existing.conflict;
                            if (
                                !entry.packed,
                                entry.size,
                                entry.modified,
                                entry.archived,
                                &entry.path,
                            ) < (
                                !existing.packed,
                                existing.size,
                                existing.modified,
                                existing.archived,
                                &existing.path,
                            ) {
                                entry = existing.clone();
                            }
                            entry.conflict = conflict;
                        }
                        entries.insert(entry.id.clone(), entry);
                        true
                    }
                    Ok(None) => true,
                    Err(_) => false,
                }
            });
        }
        if self.app == AppKind::Codex && !entries.is_empty() {
            let names = self.codex_names();
            for entry in entries.values_mut() {
                let name = names.get(&entry.native_id);
                entry.titled = name.is_some();
                entry.title = name.unwrap_or(&entry.log_title).clone();
            }
        }
        (entries, complete)
    }

    /// The names Codex gave its threads. It adds a line each time, so the last
    /// one counts.
    fn codex_names(&self) -> BTreeMap<String, String> {
        let read = || -> io::Result<Vec<u8>> {
            let mut file = open_source_file(&self.root, &self.root.join(CODEX_NAMES))?;
            let size = file.metadata()?.len();
            file.seek(SeekFrom::Start(size.saturating_sub(CODEX_NAMES_MAX)))?;
            let mut raw = Vec::new();
            file.take(CODEX_NAMES_MAX).read_to_end(&mut raw)?;
            Ok(raw)
        };
        read()
            .unwrap_or_default()
            .split(|byte| *byte == b'\n')
            .filter_map(|line| {
                let value: Value = serde_json::from_slice(line).ok()?;
                let name = first_line(value["thread_name"].as_str()?);
                (!name.is_empty()).then(|| Some((value["id"].as_str()?.to_lowercase(), name)))?
            })
            .collect()
    }

    /// The logs of one conversation, wherever its App keeps them now, and when
    /// each was last written.
    pub fn find(&self, native_id: &str) -> Vec<(PathBuf, Option<SystemTime>)> {
        let mut found = Vec::new();
        for (base, _, depth) in self.log_roots() {
            walk(&base, depth, &mut |path, metadata| {
                if self.native_id(&path).as_deref() == Some(native_id) {
                    found.push((path, metadata.modified().ok()));
                }
                true
            });
        }
        found
    }

    fn native_id(&self, path: &Path) -> Option<String> {
        let name = path.file_name()?.to_str()?;
        let stem = match self.app {
            AppKind::Codex => name.strip_suffix(PACKED).unwrap_or(name),
            AppKind::Claude => name,
        }
        .strip_suffix(".jsonl")?;
        let raw = match self.app {
            AppKind::Codex if stem.starts_with("rollout-") => {
                stem.get(stem.len().checked_sub(36)?..)?
            }
            AppKind::Codex => return None,
            AppKind::Claude => stem,
        };
        Some(uuid::Uuid::parse_str(raw).ok()?.to_string())
    }

    fn entry(
        &self,
        path: PathBuf,
        native_id: String,
        archived: bool,
        previous: Option<&Entry>,
    ) -> io::Result<Option<Entry>> {
        let packed = path.extension().is_some_and(|kind| kind == "zst");
        let file = open_source_file(&self.root, &path)?;
        let metadata = file.metadata()?;
        let file_id = file_identity(&file, &metadata);
        let mut file = if packed {
            LogFile::Packed(io::Cursor::new(unpack(file, PACKED_HEAD)?.into()))
        } else {
            LogFile::Plain(file)
        };
        let records = tail::after(&mut file, 0, META_LINES, MAX_LINE)?.records;
        if records.is_empty() {
            return Ok(None);
        }
        let mut cwd = None;
        let mut title = None;
        let mut titled = false;
        let mut recognized = false;
        let mut by_rma = false;
        let mut bot = None;
        for record in records.iter().filter_map(|r| r.value.as_ref()) {
            if let Some(value) = self.metadata_cwd(record, &native_id) {
                recognized = true;
                if cwd.is_none() {
                    cwd = value.map(str::to_owned);
                }
            }
            by_rma |= started_by_rma(self.app, record);
            if bot.is_none() {
                bot = texts(self.app, record).find_map(crate::ledger::briefed_bot);
            }
            if title.is_none() {
                title = item(self.app, 0, record)
                    .filter(|item| item.role == "user")
                    .map(|item| first_line(&item.text))
                    .filter(|line| !line.is_empty());
            }
        }
        if !recognized {
            return Ok(None);
        }
        let modified = metadata.modified().ok();
        let recent =
            !packed && modified.is_some_and(|at| at.elapsed().is_ok_and(|age| age < RUNNING_FOR));
        // An old log is read only as far as its title needs.
        let depth = match (recent, self.app) {
            (true, _) => TURN_LINES,
            (false, AppKind::Claude) => TITLE_LINES,
            (false, AppKind::Codex) => 0,
        };
        let latest = if depth == 0 {
            Vec::new()
        } else {
            tail::latest(&mut file, None, depth, MAX_LINE)?.records
        };
        let running = recent
            && turn_open(self.app, latest.iter().filter_map(|r| r.value.as_ref())) == Some(true);
        if self.app == AppKind::Claude {
            // The name typed there counts over the one Claude Code wrote.
            let newest = |kind: &str, field: &str| {
                latest
                    .iter()
                    .rev()
                    .take(TITLE_LINES)
                    .filter_map(|record| record.value.as_ref())
                    .filter(|value| {
                        value["type"] == kind && value["sessionId"] == native_id.as_str()
                    })
                    .filter_map(|value| value[field].as_str().map(first_line))
                    .find(|name| !name.is_empty())
            };
            if let Some(name) =
                newest("custom-title", "customTitle").or_else(|| newest("ai-title", "aiTitle"))
            {
                title = Some(name);
                titled = true;
            }
        }
        let first_record = records
            .first()
            .and_then(|r| r.value.as_ref())
            .map(Value::to_string)
            .unwrap_or_default();
        let id = stable_id(&[&self.id, &native_id]);
        let base = stable_id(&[&id, &file_id, &first_record]);
        let generation = match previous {
            Some(old)
                if old.size > metadata.len()
                    || (old.size == metadata.len() && old.modified != modified) =>
            {
                format!("{}{base}", uuid::Uuid::new_v4().simple())
            }
            Some(old) if old.generation.ends_with(&base) => old.generation.clone(),
            _ => base,
        };
        let title = title
            .filter(|s| !s.is_empty())
            .or(bot.map(first_line))
            .unwrap_or_else(|| "Untitled chat".into());
        Ok(Some(Entry {
            id,
            source_id: self.id.clone(),
            app: self.app,
            log_title: title.clone(),
            title,
            titled,
            cwd,
            updated_at: modified.map_or(0, millis),
            // A log that was copied here is older than its file.
            created_at: metadata
                .created()
                .ok()
                .map(|at| millis(modified.map_or(at, |changed| at.min(changed)))),
            archived,
            conflict: false,
            generation,
            running,
            by_rma,
            native_id,
            packed,
            path,
            modified,
            size: metadata.len(),
            file_id,
        }))
    }

    fn metadata_cwd<'a>(&self, record: &'a Value, id: &str) -> Option<Option<&'a str>> {
        match self.app {
            AppKind::Codex if record["type"] == "session_meta" => {
                let p = &record["payload"];
                let subagent = p["source"].as_object().is_some_and(|source| {
                    source.keys().any(|k| k.eq_ignore_ascii_case("subagent"))
                });
                if !subagent && p["id"].as_str() == Some(id) {
                    Some(p["cwd"].as_str())
                } else {
                    None
                }
            }
            AppKind::Claude
                if record["sessionId"].as_str() == Some(id)
                    && record["isSidechain"] != true
                    && matches!(
                        record["type"].as_str(),
                        Some("user" | "assistant" | "custom-title" | "ai-title")
                    ) =>
            {
                Some(record["cwd"].as_str())
            }
            _ => None,
        }
    }
}

/// Whether the last turn in these records is still going, newest record last.
/// None where they say nothing of a turn.
pub(super) fn turn_open<'a>(
    app: AppKind,
    records: impl DoubleEndedIterator<Item = &'a Value>,
) -> Option<bool> {
    match app {
        // Each turn is bracketed. With neither end in sight, a long one is under way.
        AppKind::Codex => {
            let mut any = false;
            for record in records.rev() {
                any = true;
                if record["type"] == "event_msg" {
                    match record["payload"]["type"].as_str() {
                        Some("task_started" | "turn_started") => return Some(true),
                        Some("task_complete" | "turn_complete" | "turn_aborted") => {
                            return Some(false);
                        }
                        _ => {}
                    }
                }
            }
            any.then_some(true)
        }
        AppKind::Claude => records.rev().find_map(|record| {
            if record["isSidechain"] == true || record["isMeta"] == true {
                return None;
            }
            let message = &record["message"];
            match record["type"].as_str()? {
                // The reply's reasoning is written before its words, with the same reason.
                "assistant" => Some(
                    !matches!(
                        message["stop_reason"].as_str(),
                        Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal")
                    ) || message["content"]
                        .as_array()
                        .and_then(|blocks| blocks.last())
                        .is_some_and(|block| block["type"] == "thinking"),
                ),
                "user" => user_turn(&message["content"]),
                _ => None,
            }
        }),
    }
}

/// What a user record says of the turn: begun, stopped by the person, or
/// nothing (the App's own notes about a command it ran by itself).
fn user_turn(content: &Value) -> Option<bool> {
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let texts = || {
        content
            .as_str()
            .into_iter()
            .chain(blocks.iter().filter_map(|block| block["text"].as_str()))
    };
    if texts().any(|text| {
        text.trim_start()
            .starts_with("[Request interrupted by user")
    }) {
        return Some(false);
    }
    let speaks = texts().any(display_text)
        || blocks.iter().any(|block| {
            matches!(
                block["type"].as_str(),
                Some("tool_result" | "image" | "document")
            )
        });
    speaks.then_some(true)
}

fn compatible_copies(source: &Source, left: &Entry, right: &Entry) -> io::Result<bool> {
    let mut a = open_source_file(&source.root, &left.path)?;
    let mut b = open_source_file(&source.root, &right.path)?;
    let mut remaining = left.size.min(right.size);
    let mut x = [0; 8192];
    let mut y = [0; 8192];
    while remaining > 0 {
        let count = remaining.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..count])?;
        b.read_exact(&mut y[..count])?;
        if x[..count] != y[..count] {
            return Ok(false);
        }
        remaining -= count as u64;
    }
    Ok(true)
}

fn walk(path: &Path, depth: usize, visit: &mut impl FnMut(PathBuf, Metadata) -> bool) -> bool {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return false;
    };
    if linked(&metadata) {
        return false;
    }
    let Ok(children) = fs::read_dir(path) else {
        return false;
    };
    let mut complete = true;
    for child in children {
        let Ok(child) = child else {
            complete = false;
            continue;
        };
        let path = child.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            complete = false;
            continue;
        };
        if linked(&metadata) {
            continue;
        }
        if metadata.is_dir() && depth > 0 {
            complete &= walk(&path, depth - 1, visit);
        } else if metadata.is_file()
            && (depth == 0 || path.extension().is_some_and(|s| s == "jsonl" || s == "zst"))
        {
            complete &= visit(path, metadata);
        }
    }
    complete
}

fn linked(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub(super) fn local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let mut components = path.components();
    let drive = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return false,
        },
        _ => return false,
    };
    if components.next() != Some(Component::RootDir) {
        return false;
    }
    let root = [u16::from(drive), b':' as u16, b'\\' as u16, 0];
    // A terminated local drive name, not a UNC path or network mapping.
    // GetDriveTypeW: 2 removable, 3 fixed, 6 RAM disk.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
        return false;
    }
    let mut checked = PathBuf::from(format!("{}:\\", char::from(drive)));
    for component in components {
        let Component::Normal(name) = component else {
            return false;
        };
        checked.push(name);
        match fs::symlink_metadata(&checked) {
            Ok(metadata) if linked(&metadata) => return false,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(_) => return false,
        }
    }
    true
}

#[cfg(not(windows))]
pub(super) fn local_path(path: &Path) -> bool {
    path.is_absolute()
}

pub(super) fn open_source_file(root: &Path, path: &Path) -> io::Result<File> {
    if !local_path(root) || (cfg!(windows) && !local_path(path)) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let resolved_root = root.canonicalize()?;
    if resolved_root != root {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let path = path.canonicalize()?;
    if !path.starts_with(root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let file = File::open(&path)?;
    let final_path = opened_path(&file, &path)?;
    if !final_path.starts_with(root) || !file.metadata()?.is_file() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn opened_path(file: &File, _: &Path) -> io::Result<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut name = vec![0u16; 32768];
    // The handle remains owned by File, and name has room for name.len() UTF-16 units.
    let n = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            0,
        )
    } as usize;
    if n == 0 || n >= name.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&name[..n])))
}

#[cfg(target_os = "linux")]
fn opened_path(file: &File, _: &Path) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn opened_path(file: &File, _: &Path) -> io::Result<PathBuf> {
    use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
    let mut name = [0 as libc::c_char; libc::PATH_MAX as usize];
    // F_GETPATH writes at most PATH_MAX bytes to a caller-owned buffer.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, name.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let name = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) };
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes())))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn opened_path(_: &File, _: &Path) -> io::Result<PathBuf> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg_attr(windows, allow(unsafe_code))]
pub(super) fn file_identity(_file: &File, _metadata: &Metadata) -> String {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The file handle is live and info points to a writable initialized value.
        if unsafe { GetFileInformationByHandle(_file.as_raw_handle(), &mut info) } != 0 {
            return format!(
                "{}:{}:{}",
                info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
            );
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}", _metadata.dev(), _metadata.ino())
    }
    #[cfg(not(unix))]
    format!("{:?}", _metadata.created().ok())
}

fn started_by_rma(app: AppKind, record: &Value) -> bool {
    match app {
        AppKind::Codex => {
            record["type"] == "session_meta"
                && record["payload"]["originator"]
                    .as_str()
                    .is_some_and(|name| RMA_IN_CODEX.contains(&name))
        }
        AppKind::Claude => record["entrypoint"] == RMA_IN_CLAUDE,
    }
}

/// The texts of a message record, as the App has them.
fn texts(app: AppKind, record: &Value) -> impl Iterator<Item = &str> {
    let content = match app {
        AppKind::Codex => &record["payload"]["content"],
        AppKind::Claude => &record["message"]["content"],
    };
    let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
    content
        .as_str()
        .into_iter()
        .chain(blocks.iter().filter_map(|block| block["text"].as_str()))
}

fn first_line(text: &str) -> String {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim()
        .chars()
        .take(180)
        .collect()
}

pub(super) fn display_text(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty()
        && ![
            "<environment_context>",
            "<user_instructions>",
            "<developer_instructions>",
            "<system-reminder>",
            "<local-command-",
            "<command-name>",
            "<command-message>",
            "<command-args>",
            "<INSTRUCTIONS>",
            "# AGENTS.md instructions for ",
            "# AGENTS.md instructions",
            "<app-context>",
            "<skills_instructions>",
            "<turn_aborted>",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

pub(super) fn item(app: AppKind, offset: u64, record: &Value) -> Option<Item> {
    if app == AppKind::Codex
        && record["type"] == "response_item"
        && matches!(
            record["payload"]["type"].as_str(),
            Some(
                "function_call"
                    | "function_call_output"
                    | "custom_tool_call"
                    | "custom_tool_call_output"
                    | "web_search_call"
                    | "file_search_call"
                    | "local_shell_call"
                    | "image_generation_call"
            )
        )
    {
        return Some(Item {
            id: offset,
            role: "tool",
            text: "Tool activity".into(),
            limited: true,
        });
    }
    if app == AppKind::Claude
        && record["isSidechain"] != true
        && matches!(record["type"].as_str(), Some("user" | "assistant"))
        && record["message"]["content"]
            .as_array()
            .is_some_and(|blocks| {
                !blocks.iter().any(|block| block["type"] == "text")
                    && blocks.iter().any(|block| {
                        matches!(block["type"].as_str(), Some("tool_use" | "tool_result"))
                    })
            })
    {
        return Some(Item {
            id: offset,
            role: "tool",
            text: "Tool activity".into(),
            limited: true,
        });
    }
    let message = match app {
        AppKind::Codex
            if record["type"] == "response_item" && record["payload"]["type"] == "message" =>
        {
            &record["payload"]
        }
        AppKind::Claude
            if matches!(record["type"].as_str(), Some("user" | "assistant"))
                && record["isSidechain"] != true
                && record["isMeta"] != true
                && record["isCompactSummary"] != true =>
        {
            &record["message"]
        }
        _ => return None,
    };
    let role = match message["role"].as_str()? {
        "user" => "user",
        "assistant" => "assistant",
        _ => return None,
    };
    let content = &message["content"];
    let mut limited = false;
    // What RMA added to a message is for the App alone.
    let shown = |text| {
        let text = if role == "user" {
            crate::ledger::own_words(text)
        } else {
            text
        };
        display_text(text).then_some(text)
    };
    let mut text = if let Some(value) = content.as_str().and_then(shown) {
        value.to_owned()
    } else {
        content
            .as_array()?
            .iter()
            .filter_map(|block| match block["type"].as_str()? {
                "input_text" | "output_text" | "text" => block["text"].as_str().and_then(shown),
                "input_image" | "image" | "document" | "tool_use" | "tool_result" => {
                    limited = true;
                    None
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    if text.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        limited = true;
    }
    if text.is_empty() && !limited {
        return None;
    }
    Some(Item {
        id: offset,
        role,
        text,
        limited,
    })
}

/// An open log, as its lines read.
pub(super) enum LogFile {
    Plain(File),
    Packed(io::Cursor<Arc<[u8]>>),
}

impl Read for LogFile {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(file) => file.read(into),
            Self::Packed(bytes) => bytes.read(into),
        }
    }
}

impl Seek for LogFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            Self::Plain(file) => file.seek(to),
            Self::Packed(bytes) => bytes.seek(to),
        }
    }
}

type Frame<R> =
    ruzstd::decoding::StreamingDecoder<io::BufReader<R>, ruzstd::decoding::FrameDecoder>;

/// A compressed log's bytes, unpacked as they are read. Codex may write it in
/// more than one frame.
pub(super) struct Unpacked<R: Read> {
    /// The file, between two frames.
    file: Option<io::BufReader<R>>,
    frame: Option<Frame<R>>,
}

impl<R: Read> Unpacked<R> {
    pub fn new(file: R) -> Self {
        Self {
            file: Some(io::BufReader::new(file)),
            frame: None,
        }
    }
}

impl<R: Read> Read for Unpacked<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(frame) = &mut self.frame {
                let n = frame.read(into)?;
                if n > 0 {
                    return Ok(n);
                }
            }
            if let Some(frame) = self.frame.take() {
                self.file = Some(frame.into_inner());
            }
            let Some(mut file) = self.file.take() else {
                return Ok(0);
            };
            if file.fill_buf()?.is_empty() {
                return Ok(0);
            }
            let frame = Frame::new(file)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;
            self.frame = Some(frame);
        }
    }
}

/// The first `limit` bytes of a compressed log.
pub(super) fn unpack(file: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    Unpacked::new(file).take(limit).read_to_end(&mut out)?;
    Ok(out)
}

pub(super) fn cursor(
    file: &mut (impl Read + Seek),
    generation: &str,
    offset: u64,
) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut block = [0; 64 * 1024];
    let mut hash = Sha256::new();
    let mut remaining = offset;
    while remaining > 0 {
        let size = remaining.min(block.len() as u64) as usize;
        file.read_exact(&mut block[..size])?;
        hash.update(&block[..size]);
        remaining -= size as u64;
    }
    let checksum = hash.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Ok(format!("{generation}:{offset}:{checksum}"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn codex_includes_desktop_exec_and_archived_without_nested_agents() {
        let dir = tempfile::tempdir().unwrap();
        let source = Source::new(AppKind::Codex, dir.path().to_path_buf(), None);
        let a = "01800000-0000-7000-8000-000000000001";
        let b = "01800000-0000-7000-8000-000000000002";
        let c = "01800000-0000-7000-8000-000000000003";
        for (folder, id, start) in [
            ("sessions/2026/12/09", a, serde_json::json!("appServer")),
            ("archived_sessions", b, serde_json::json!("exec")),
            (
                "sessions/2026/12/09",
                c,
                serde_json::json!({"subagent":"review"}),
            ),
        ] {
            let folder = dir.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            let mut file =
                File::create(folder.join(format!("rollout-2026-12-09T14-00-00-{id}.jsonl")))
                    .unwrap();
            writeln!(
                file,
                "{}",
                serde_json::json!({
                    "type":"session_meta","payload":{"id":id,"source":start,"cwd":"C:/scratch"}
                })
            )
            .unwrap();
            writeln!(file, "{}", serde_json::json!({
                "type":"response_item","payload":{"type":"message","role":"user","content":[
                    {"type":"input_text","text":"<environment_context>injected</environment_context>"},
                    {"type":"input_text","text":"A real question"}
                ]}
            })).unwrap();
        }
        let scan = source.scan(&Default::default(), None).0;
        assert_eq!(scan.len(), 2);
        assert!(scan.values().any(|e| e.archived));
        assert!(scan.values().all(|e| e.title == "A real question"));
    }

    fn open(app: AppKind, records: &[Value]) -> bool {
        turn_open(app, records.iter()) == Some(true)
    }

    #[test]
    fn a_claude_turn_is_open_until_its_last_words_or_a_stop() {
        use serde_json::json;
        let user =
            |content: Value| json!({"type":"user","message":{"role":"user","content":content}});
        let said = |stop: Value, kind: &str| json!({"type":"assistant","message":{"role":"assistant","stop_reason":stop,"content":[{"type":kind}]}});
        let ask = user(json!("Fix it"));
        let tool = said(json!("tool_use"), "tool_use");
        let result = user(json!([{"type":"tool_result","content":"ok"}]));
        let done = said(json!("end_turn"), "text");
        let noise = json!({"type":"system","subtype":"stop_hook_summary"});
        let claude = |records: &[&Value]| {
            open(
                AppKind::Claude,
                &records.iter().map(|r| (*r).clone()).collect::<Vec<_>>(),
            )
        };
        assert!(!claude(&[]));
        assert!(claude(&[&ask]));
        assert!(claude(&[&ask, &tool, &noise]));
        assert!(claude(&[&ask, &tool, &result]));
        assert!(claude(&[&ask, &said(json!("end_turn"), "thinking")]));
        assert!(claude(&[&ask, &said(Value::Null, "text")]));
        assert!(!claude(&[&ask, &done, &noise]));
        // A subagent's own records say nothing about the chat.
        let mut side = tool.clone();
        side["isSidechain"] = json!(true);
        assert!(!claude(&[&ask, &done, &side]));
        // Nor does a command the App answered by itself.
        let command = user(json!("<command-name>/model</command-name>"));
        assert!(!claude(&[&ask, &done, &command]));
        let stopped =
            user(json!([{"type":"text","text":"[Request interrupted by user for tool use]"}]));
        assert!(!claude(&[&ask, &tool, &stopped]));
    }

    #[test]
    fn a_codex_turn_is_open_between_its_two_events() {
        let event = |kind: &str| serde_json::json!({"type":"event_msg","payload":{"type":kind}});
        let item = serde_json::json!({"type":"response_item","payload":{}});
        let codex = |records: &[Value]| open(AppKind::Codex, records);
        assert!(!codex(&[]));
        assert!(codex(&[
            event("task_complete"),
            event("task_started"),
            item.clone()
        ]));
        assert!(!codex(&[
            event("task_started"),
            item.clone(),
            event("task_complete"),
            event("token_count")
        ]));
        assert!(!codex(&[event("task_started"), event("turn_aborted")]));
        assert!(
            codex(&[item.clone(), item]),
            "a long turn whose start is out of reach"
        );
    }

    #[test]
    fn a_log_left_alone_is_not_running() {
        let dir = tempfile::tempdir().unwrap();
        let source = Source::new(AppKind::Claude, dir.path().to_path_buf(), None);
        let id = "01800000-0000-7000-8000-000000000001";
        let folder = dir.path().join("projects").join("one");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{id}.jsonl"));
        let line = serde_json::json!({
            "type":"user","sessionId":id,"message":{"role":"user","content":"Fix it"}
        });
        fs::write(&path, format!("{line}\n")).unwrap();
        let running = || {
            source
                .scan(&Default::default(), None)
                .0
                .values()
                .next()
                .unwrap()
                .running
        };
        assert!(running());
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - RUNNING_FOR * 2)
            .unwrap();
        assert!(!running());
    }

    #[test]
    fn claude_keeps_stored_cwd_and_dedupes_exact_copies() {
        let dir = tempfile::tempdir().unwrap();
        let source = Source::new(AppKind::Claude, dir.path().to_path_buf(), None);
        let id = "01800000-0000-7000-8000-000000000001";
        let message = serde_json::json!({
            "type":"user","sessionId":id,"uuid":"msg1","cwd":"C:/missing folder",
            "message":{"role":"user","content":"Hello from the editor"}
        });
        for key in ["one", "two", "one/nested/subagents"] {
            let root = dir.path().join("projects").join(key);
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join(format!("{id}.jsonl")), format!("{message}\n")).unwrap();
        }
        let scan = source.scan(&Default::default(), None).0;
        assert_eq!(scan.len(), 1);
        assert_eq!(
            scan.values().next().unwrap().cwd.as_deref(),
            Some("C:/missing folder")
        );
        assert!(!scan.values().next().unwrap().conflict);
    }
}
