//! The owner's own file manager: browse, read, save, and move things about.
//!
//! Everything here blocks, so callers run it off the async threads. The words
//! of an error are for the person who pressed the button.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use grep_regex::RegexMatcherBuilder;
use grep_searcher::sinks::Lossy;
use grep_searcher::{BinaryDetection, SearcherBuilder};
use ignore::WalkState;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::disk::{self, Fence, Stop, real};
use super::native::identity;
use super::search::Walk;
use super::text::{Lf, decode};
use crate::paths::{home_dir, show};

/// The most entries one folder answers with.
pub const MOST_ENTRIES: usize = 10_000;
/// The largest file that opens as text.
pub const MOST_TEXT: u64 = 2 * 1024 * 1024;
/// The most bytes one read or one part of an upload carries.
pub const PART: usize = 1024 * 1024;
/// How long something stays in the bin.
pub const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const MOST_FOUND: usize = 200;
const SEARCH_TIME: Duration = Duration::from_secs(12);
/// Below this many names, what git ignores is searched as well.
const FEW_FOUND: usize = 50;
const LINE_CHARS: usize = 300;
/// The bin on a disk that does not hold RMA's own data.
const BIN_NAME: &str = ".rma-bin";
/// The end of an upload's name until it is whole.
const PART_END: &str = ".rma-part";
/// How long an upload that stopped can still go on.
const PART_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum FilesError {
    #[error("{0} is not there any more.")]
    Missing(String),
    #[error("{0} is already there.")]
    Exists(String),
    #[error("{0} was changed meanwhile.")]
    Changed(String),
    /// The disk has no room for a bin of its own.
    #[error("{0} is on a disk where RMA cannot keep a bin.")]
    NoBin(String),
    #[error("Stopped.")]
    Stopped,
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
}

impl FilesError {
    /// The word a console tells these apart by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing(_) => "missing",
            Self::Exists(_) => "exists",
            Self::Changed(_) => "changed",
            Self::NoBin(_) => "no-bin",
            Self::Stopped => "stopped",
            Self::Refused(_) => "refused",
            Self::Failed(_) => "failed",
        }
    }
}

type Result<T> = std::result::Result<T, FilesError>;

fn failed(path: &Path, error: &io::Error) -> FilesError {
    let name = show(path);
    if disk::busy(error) {
        return FilesError::Failed(format!("{name} is in use by another program."));
    }
    match error.kind() {
        ErrorKind::NotFound => FilesError::Missing(name),
        ErrorKind::AlreadyExists => FilesError::Exists(name),
        ErrorKind::PermissionDenied => {
            FilesError::Refused(format!("RMA is not allowed to do this with {name}."))
        }
        ErrorKind::StorageFull => FilesError::Failed("The disk is full.".into()),
        _ => FilesError::Failed(format!("{name}: {error}.")),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    /// A link: its size, time and kind are those of what it leads to.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub link: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub size: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    /// More were there than are listed.
    pub more: bool,
}

#[derive(Debug, Serialize)]
pub struct Place {
    pub name: String,
    pub path: String,
    /// `home`, `folder` or `disk`.
    pub kind: &'static str,
}

#[derive(Debug, Serialize)]
pub struct About {
    pub path: String,
    #[serde(flatten)]
    pub entry: Entry,
    pub read_only: bool,
}

#[derive(Debug, Serialize)]
pub struct Text {
    pub path: String,
    #[serde(rename = "content")]
    pub text: String,
    /// What the file held when it was read. A save names it.
    pub stamp: String,
    pub size: u64,
    pub modified_ms: u64,
    pub read_only: bool,
    /// Said when saving keeps an encoding other than UTF-8.
    pub encoding: Option<&'static str>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Match {
    /// Relative to the searched folder, with `/`.
    pub path: String,
    pub folder: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Found {
    pub matches: Vec<Match>,
    /// The search ended before it saw everything.
    pub more: bool,
}

/// One press of Delete: what went into the bin together.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Binned {
    pub id: String,
    pub at_ms: u64,
    pub items: Vec<BinnedItem>,
    /// Why the rest of what was asked for stayed where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Binned {
    /// What a console is told of it.
    pub fn view(&self) -> serde_json::Value {
        let items: Vec<_> = self
            .items
            .iter()
            .map(|item| {
                serde_json::json!({
                    "name": item.name,
                    "from": item.from.parent().map(show),
                    "folder": item.folder,
                })
            })
            .collect();
        serde_json::json!({
            "id": self.id, "at_ms": self.at_ms, "items": items, "problem": self.problem,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinnedItem {
    pub name: String,
    pub from: PathBuf,
    pub folder: bool,
    kept: PathBuf,
}

/// How far a copy, a move or a delete is, and how to stop it.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    stop: AtomicBool,
}

impl Progress {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn go_on(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(FilesError::Stopped);
        }
        Ok(())
    }
}

/// The files of this computer, except RMA's own.
#[derive(Clone)]
pub struct Files {
    /// RMA's own folder. The bin is in it.
    data: PathBuf,
    /// Folders that stay closed, `data` among them.
    private: Vec<PathBuf>,
}

impl Files {
    /// `private` are more folders with keys in them.
    pub fn new(data: PathBuf, mut private: Vec<PathBuf>) -> Self {
        private.push(data.clone());
        Self { data, private }
    }

    fn fence(&self) -> Fence {
        // Nothing in RMA's folder is open: the folder let through is not there.
        Fence::new(&self.private, &self.data.join("none").join("none"))
    }

    /// The real path of something to look into, links followed.
    pub fn inside(&self, path: &Path) -> Result<PathBuf> {
        if !path.is_absolute() {
            return Err(FilesError::Refused("This is not a whole path.".into()));
        }
        let fence = self.fence();
        fence.open(path).map_err(|why| {
            if fence.hides(&real(path)) {
                FilesError::Refused("RMA keeps its own keys in this folder.".into())
            } else {
                FilesError::Refused(why)
            }
        })
    }

    /// The path of something to change: its folder is real, and a link at the
    /// end stays the link.
    fn itself(&self, path: &Path) -> Result<PathBuf> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(FilesError::Refused(format!(
                "{} cannot be changed.",
                show(path)
            )));
        };
        let at = self.inside(parent)?.join(name);
        let fence = self.fence();
        if fence.hides(&at) || fence.has_private(&at) {
            return Err(FilesError::Refused(format!(
                "RMA's own data is in {}, so it stays.",
                show(path)
            )));
        }
        if home_dir().is_some_and(|home| disk::key(&real(&home)) == disk::key(&at)) {
            return Err(FilesError::Refused("The home folder stays.".into()));
        }
        Ok(at)
    }

    /// Something to change that has to be there.
    fn existing(&self, path: &Path) -> Result<PathBuf> {
        let at = self.itself(path)?;
        fs::symlink_metadata(&at).map_err(|e| failed(path, &e))?;
        Ok(at)
    }

    /// Where browsing can start on this system.
    pub fn places(&self) -> Vec<Place> {
        let mut places = Vec::new();
        if let Some(home) = home_dir() {
            places.push(Place {
                name: "Home".into(),
                path: show(&home),
                kind: "home",
            });
            for name in ["Desktop", "Documents", "Downloads"] {
                let path = home.join(name);
                if path.is_dir() {
                    places.push(Place {
                        name: name.into(),
                        path: show(&path),
                        kind: "folder",
                    });
                }
            }
        }
        places.extend(disks());
        places
    }

    pub fn list(&self, path: &Path) -> Result<Listing> {
        let at = self.inside(path)?;
        let fence = self.fence();
        let private_below = fence.matters_below(&at);
        let read = fs::read_dir(&at).map_err(|e| failed(path, &e))?;
        let mut entries = Vec::new();
        let mut more = false;
        for entry in read {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            // A name that is not text cannot be asked for by its name.
            let Some(name) = name.to_str() else { continue };
            let child = at.join(name);
            if name.ends_with(PART_END) {
                clear_old_part(&child);
                continue;
            }
            if name == BIN_NAME || private_below && fence.hides(&child) {
                continue;
            }
            if entries.len() == MOST_ENTRIES {
                more = true;
                break;
            }
            if let Ok(entry) = look(&child, name) {
                entries.push(entry);
            }
        }
        Ok(Listing {
            path: show(path),
            parent: path.parent().map(show),
            entries,
            more,
        })
    }

    pub fn about(&self, path: &Path) -> Result<About> {
        let at = self.inside(path)?;
        let name = path.file_name().map_or_else(
            || show(path),
            |name: &OsStr| name.to_string_lossy().into_owned(),
        );
        let entry = look(&at, &name).map_err(|e| failed(path, &e))?;
        Ok(About {
            path: show(path),
            read_only: !entry.folder && !writable(&at),
            entry,
        })
    }

    /// Up to [`PART`] bytes from `from`. `modified_ms` is what the reader
    /// started with, so the parts of one file are never those of two.
    pub fn read(
        &self,
        path: &Path,
        from: u64,
        size: usize,
        modified_ms: Option<u64>,
    ) -> Result<Vec<u8>> {
        let at = self.inside(path)?;
        let meta = fs::metadata(&at).map_err(|e| failed(path, &e))?;
        if !meta.is_file() {
            return Err(FilesError::Refused(format!(
                "{} is not a file.",
                show(path)
            )));
        }
        if modified_ms.is_some_and(|then| then != modified(&meta)) {
            return Err(FilesError::Changed(show(path)));
        }
        let mut file = File::open(&at).map_err(|e| failed(path, &e))?;
        file.seek(SeekFrom::Start(from))
            .map_err(|e| failed(path, &e))?;
        let mut bytes = Vec::with_capacity(size.min(PART));
        file.take(size.min(PART) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| failed(path, &e))?;
        Ok(bytes)
    }

    pub fn text(&self, path: &Path) -> Result<Text> {
        let at = self.inside(path)?;
        let meta = fs::metadata(&at).map_err(|e| failed(path, &e))?;
        if !meta.is_file() {
            return Err(FilesError::Refused(format!(
                "{} is not a file.",
                show(path)
            )));
        }
        if meta.len() > MOST_TEXT {
            return Err(FilesError::Refused(
                "This file is too large to open.".into(),
            ));
        }
        let bytes = fs::read(&at).map_err(|e| failed(path, &e))?;
        let decoded =
            decode(&bytes).ok_or_else(|| FilesError::Refused("This file is not text.".into()))?;
        Ok(Text {
            path: show(path),
            stamp: stamp(&bytes),
            size: bytes.len() as u64,
            modified_ms: modified(&meta),
            // What cannot be written back as it was is only for reading.
            read_only: !decoded.exact || lone_cr(&decoded.text) || !writable(&at),
            encoding: decoded.encoding.name(),
            text: decoded.text,
        })
    }

    /// Saves text over a file that still holds what `stamp` says, or over
    /// whatever is there when `stamp` is `None`. The file keeps its encoding,
    /// and its line ends where `text` has only LF.
    pub fn save(&self, path: &Path, text: &str, stamped: Option<&str>) -> Result<Text> {
        let at = self.inside(path)?;
        let before = match fs::read(&at) {
            Ok(before) => Some(before),
            Err(e) if e.kind() == ErrorKind::NotFound && stamped.is_none() => None,
            Err(e) => return Err(failed(path, &e)),
        };
        if let (Some(before), Some(stamped)) = (&before, stamped) {
            if stamp(before) != stamped {
                return Err(FilesError::Changed(show(path)));
            }
        }
        let bytes = match before.as_deref().and_then(decode) {
            Some(decoded) => {
                let text = with_line_ends(&decoded.text, text);
                decoded.encoding.encode(&text).map_err(|_| {
                    FilesError::Refused(
                    "This file is in an old encoding that cannot hold a character in the new text."
                        .into(),
                )
                })?
            }
            None => text.as_bytes().to_vec(),
        };
        disk::write(&at, &bytes).map_err(|e| failed(path, &e))?;
        self.text(path)
    }

    /// Makes an empty file or folder. Never over something that is there.
    pub fn create(&self, parent: &Path, name: &str, folder: bool) -> Result<String> {
        name_fits(name)?;
        let path = parent.join(name);
        let at = self.itself(&path)?;
        let made = if folder {
            fs::create_dir(&at)
        } else {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&at)
                .map(drop)
        };
        made.map_err(|e| {
            // Windows says "not allowed" where a folder already has the name.
            if fs::symlink_metadata(&at).is_ok() {
                FilesError::Exists(show(&path))
            } else {
                failed(&path, &e)
            }
        })?;
        Ok(show(&path))
    }

    pub fn rename(&self, path: &Path, name: &str) -> Result<String> {
        name_fits(name)?;
        let to = path.with_file_name(name);
        let (at, goes) = (self.existing(path)?, self.itself(&to)?);
        // The same name in another case is a rename too.
        if disk::key(&at) != disk::key(&goes) && fs::symlink_metadata(&goes).is_ok() {
            return Err(FilesError::Exists(show(&to)));
        }
        fs::rename(&at, &goes).map_err(|e| failed(path, &e))?;
        Ok(show(&to))
    }

    /// Copies each into `folder`, beside what is there: a name that is taken
    /// gets a number. Answers with where each went.
    pub fn copy(
        &self,
        from: &[PathBuf],
        folder: &Path,
        progress: &Progress,
    ) -> Result<Vec<String>> {
        let into = self.inside(folder)?;
        let mut went = Vec::new();
        for path in from {
            let at = self.existing(path)?;
            refuse_into_itself(&at, &into)?;
            let goes = free_name(&into, name_of(&at));
            copy_whole(&at, &goes, progress)?;
            went.push(show(&goes));
        }
        Ok(went)
    }

    /// Moves each into `folder`. Nothing there is replaced.
    pub fn relocate(
        &self,
        from: &[PathBuf],
        folder: &Path,
        progress: &Progress,
    ) -> Result<Vec<String>> {
        let into = self.inside(folder)?;
        let mut ready = Vec::new();
        for path in from {
            let at = self.existing(path)?;
            refuse_into_itself(&at, &into)?;
            let goes = into.join(name_of(&at));
            if fs::symlink_metadata(&goes).is_ok() {
                return Err(FilesError::Exists(show(&goes)));
            }
            ready.push((at, goes));
        }
        let mut went = Vec::new();
        for (at, goes) in ready {
            progress.go_on()?;
            shift(&at, &goes, progress)?;
            went.push(show(&goes));
        }
        Ok(went)
    }

    /// Puts each into the bin of its own disk.
    pub fn delete(&self, paths: &[PathBuf], progress: &Progress) -> Result<Binned> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let mut binned = Binned {
            id: id.clone(),
            at_ms: now_ms(),
            items: Vec::new(),
            problem: None,
        };
        // What is past its time makes room.
        self.binned();
        let mut found = Vec::new();
        for path in paths {
            found.push((path, self.existing(path)?));
        }
        for (n, (path, at)) in found.into_iter().enumerate() {
            let done = progress
                .go_on()
                .and_then(|()| self.to_bin(&id, n, path, &at));
            match done {
                Ok(item) => {
                    binned.items.push(item);
                    // Written after each: whatever happens next, it can come back.
                    self.keep(&binned)?;
                    progress.files.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) if !binned.items.is_empty() => {
                    binned.problem = Some(e.to_string());
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(binned)
    }

    fn to_bin(&self, id: &str, n: usize, path: &Path, at: &Path) -> Result<BinnedItem> {
        let folder = fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir());
        let name = name_of(at).to_string_lossy().into_owned();
        let own = self.bin().join(id);
        let kept = own.join(n.to_string());
        private_dir(&own).map_err(|e| failed(&own, &e))?;
        let kept = match fs::rename(at, &kept) {
            Ok(()) => kept,
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                let _ = fs::remove_dir(&own);
                let there = bin_on_the_disk_of(at)
                    .ok_or_else(|| FilesError::NoBin(show(path)))?
                    .join(id);
                private_dir(&there).map_err(|e| failed(&there, &e))?;
                let kept = there.join(n.to_string());
                fs::rename(at, &kept).map_err(|e| {
                    let _ = fs::remove_dir(&there);
                    failed(path, &e)
                })?;
                kept
            }
            Err(e) => {
                let _ = fs::remove_dir(&own);
                return Err(failed(path, &e));
            }
        };
        Ok(BinnedItem {
            name,
            from: at.to_path_buf(),
            folder,
            kept,
        })
    }

    fn bin(&self) -> PathBuf {
        self.data.join("bin")
    }

    fn keep(&self, binned: &Binned) -> Result<()> {
        let list = self.bin().join(format!("{}.json", binned.id));
        let bytes = serde_json::to_vec(binned).map_err(|e| FilesError::Failed(e.to_string()))?;
        disk::write(&list, &bytes).map_err(|e| failed(&list, &e))
    }

    /// What is in the bin, newest first. What is past its time goes for good.
    pub fn binned(&self) -> Vec<Binned> {
        let Ok(read) = fs::read_dir(self.bin()) else {
            return Vec::new();
        };
        let mut all: Vec<Binned> = read
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension()? == "json").then(|| fs::read(path).ok())?
            })
            .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
            .collect();
        let old = now_ms().saturating_sub(KEPT.as_millis() as u64);
        all.retain(|binned| {
            let stays = binned.at_ms > old;
            if !stays {
                self.forget(binned);
            }
            stays
        });
        all.sort_by_key(|a| std::cmp::Reverse(a.at_ms));
        all
    }

    /// Puts back what one press deleted. A name that was taken since gets a
    /// number. Answers with where each went.
    pub fn restore(&self, id: &str, progress: &Progress) -> Result<Vec<String>> {
        let mut binned = self
            .binned()
            .into_iter()
            .find(|binned| binned.id == id)
            .ok_or_else(|| FilesError::Missing("This".into()))?;
        let mut went = Vec::new();
        while let Some(item) = binned.items.first().cloned() {
            progress.go_on()?;
            let folder = item.from.parent().unwrap_or(&item.from).to_path_buf();
            fs::create_dir_all(&folder).map_err(|e| failed(&folder, &e))?;
            let goes = free_name(&folder, name_of(&item.from));
            shift(&item.kept, &goes, progress)?;
            went.push(show(&goes));
            binned.items.remove(0);
            if !binned.items.is_empty() {
                self.keep(&binned)?;
            }
        }
        self.forget(&binned);
        Ok(went)
    }

    /// Deletes everything in the bin for good.
    pub fn empty_bin(&self) {
        for binned in self.binned() {
            self.forget(&binned);
        }
    }

    fn forget(&self, binned: &Binned) {
        for item in &binned.items {
            remove(&item.kept);
            if let Some(dir) = item.kept.parent() {
                let _ = fs::remove_dir(dir);
            }
        }
        let _ = fs::remove_dir(self.bin().join(&binned.id));
        let _ = fs::remove_file(self.bin().join(format!("{}.json", binned.id)));
    }

    /// Deletes at once, for a disk that has no bin.
    pub fn delete_for_good(&self, paths: &[PathBuf], progress: &Progress) -> Result<()> {
        for path in paths {
            progress.go_on()?;
            let at = self.existing(path)?;
            erase(&at).map_err(|e| failed(path, &e))?;
            progress.files.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    /// How much of an upload is here already. `id` is the sender's.
    pub fn received(&self, path: &Path, id: &str) -> Result<u64> {
        let part = part_of(&self.itself(path)?, id)?;
        Ok(fs::metadata(part).map_or(0, |meta| meta.len()))
    }

    /// Takes one part of an upload, which continues at `from`. The last one
    /// puts the file in place: true when it did.
    pub fn receive(
        &self,
        path: &Path,
        id: &str,
        from: u64,
        total: u64,
        replace: bool,
        bytes: &[u8],
    ) -> Result<bool> {
        name_fits(&name_of(path).to_string_lossy())?;
        let at = self.itself(path)?;
        let part = part_of(&at, id)?;
        if !replace && fs::symlink_metadata(&at).is_ok() {
            return Err(FilesError::Exists(show(path)));
        }
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&part)
            .map_err(|e| failed(path, &e))?;
        let have = file.metadata().map_err(|e| failed(path, &e))?.len();
        // A part that came twice is written over itself.
        if from > have || from + bytes.len() as u64 > total {
            return Err(FilesError::Changed(show(path)));
        }
        file.seek(SeekFrom::Start(from))
            .and_then(|_| file.write_all(bytes))
            .and_then(|()| file.set_len(from + bytes.len() as u64))
            .map_err(|e| failed(path, &e))?;
        if from + (bytes.len() as u64) < total {
            return Ok(false);
        }
        file.sync_all().map_err(|e| failed(path, &e))?;
        drop(file);
        if fs::metadata(&at).is_ok_and(|meta| meta.is_dir()) {
            let _ = fs::remove_file(&part);
            return Err(FilesError::Exists(show(path)));
        }
        fs::rename(&part, &at).map_err(|e| failed(path, &e))?;
        Ok(true)
    }

    /// Gives up an upload.
    pub fn drop_upload(&self, path: &Path, id: &str) -> Result<()> {
        let _ = fs::remove_file(part_of(&self.itself(path)?, id)?);
        Ok(())
    }

    /// Files and folders whose name has every word of `query`.
    pub fn find_names(&self, folder: &Path, query: &str, gone: &Gone) -> Result<Found> {
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(Into::into)
            .collect();
        if words.is_empty() {
            return Ok(Found {
                matches: Vec::new(),
                more: false,
            });
        }
        let at = self.inside(folder)?;
        let until = Instant::now() + SEARCH_TIME;
        let walk = Walk::new(&at, &self.fence(), &gone.0, until);
        let found = Mutex::new((Vec::<(bool, Match)>::new(), HashSet::<String>::new()));
        let mut more = false;
        for ignored_too in [false, true] {
            let whole = AtomicBool::new(true);
            walk.builder(ignored_too).build_parallel().run(|| {
                Box::new(|entry| {
                    if walk.over() {
                        whole.store(false, Ordering::Relaxed);
                        return WalkState::Quit;
                    }
                    let Ok(entry) = entry else {
                        return WalkState::Continue;
                    };
                    let name = entry.file_name().to_string_lossy().to_lowercase();
                    if name == BIN_NAME {
                        return WalkState::Skip;
                    }
                    if entry.depth() == 0
                        || name.ends_with(PART_END)
                        || !words.iter().all(|word| name.contains(word.as_str()))
                    {
                        return WalkState::Continue;
                    }
                    let Some(path) = below(&at, entry.path()) else {
                        return WalkState::Continue;
                    };
                    let mut held = found.lock().unwrap_or_else(PoisonError::into_inner);
                    if held.0.len() >= MOST_FOUND {
                        whole.store(false, Ordering::Relaxed);
                        return WalkState::Quit;
                    }
                    if held.1.insert(path.clone()) {
                        let found = Match {
                            path,
                            folder: entry.file_type().is_some_and(|kind| kind.is_dir()),
                            line: None,
                            text: None,
                        };
                        held.0.push((ignored_too, found));
                    }
                    WalkState::Continue
                })
            });
            more = !whole.into_inner();
            let held = found.lock().unwrap_or_else(PoisonError::into_inner);
            if more || held.0.len() >= FEW_FOUND {
                break;
            }
        }
        let mut matches = found.into_inner().unwrap_or_else(PoisonError::into_inner).0;
        let first = words.first().cloned().unwrap_or_default();
        // What git ignores comes after what is the person's own.
        matches.sort_by_cached_key(|(ignored, found)| {
            let name = found
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&found.path)
                .to_lowercase();
            (
                *ignored,
                !name.starts_with(&first),
                found.path.matches('/').count(),
                found.path.clone(),
            )
        });
        Ok(Found {
            matches: matches.into_iter().map(|(_, found)| found).collect(),
            more,
        })
    }

    /// Lines that hold `query`, in any case, in the files git does not ignore.
    pub fn find_text(&self, folder: &Path, query: &str, gone: &Gone) -> Result<Found> {
        let at = self.inside(folder)?;
        if query.is_empty() {
            return Err(FilesError::Refused("Type something to search for.".into()));
        }
        let matcher = RegexMatcherBuilder::new()
            .case_insensitive(true)
            .fixed_strings(true)
            .build(query)
            .map_err(|_| FilesError::Refused("This cannot be searched for.".into()))?;
        let walk = Walk::new(&at, &self.fence(), &gone.0, Instant::now() + SEARCH_TIME);
        let found = Mutex::new(Vec::<Match>::new());
        let whole = AtomicBool::new(true);
        walk.builder(false).build_parallel().run(|| {
            let mut searcher = SearcherBuilder::new()
                .binary_detection(BinaryDetection::quit(0))
                .line_number(true)
                .build();
            let (found, whole, walk, matcher, at) = (&found, &whole, &walk, &matcher, &at);
            Box::new(move |entry| {
                if walk.over() || !whole.load(Ordering::Relaxed) {
                    whole.store(false, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                let Ok(entry) = entry else {
                    return WalkState::Continue;
                };
                if entry.file_name() == BIN_NAME {
                    return WalkState::Skip;
                }
                if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                    return WalkState::Continue;
                }
                let Some(path) = below(at, entry.path()) else {
                    return WalkState::Continue;
                };
                // A file this account may not read is passed over.
                let _ = searcher.search_path(
                    matcher,
                    entry.path(),
                    Lossy(|line, text| {
                        let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                        if found.len() >= MOST_FOUND {
                            whole.store(false, Ordering::Relaxed);
                            return Ok(false);
                        }
                        found.push(Match {
                            path: path.clone(),
                            folder: false,
                            line: Some(line),
                            text: Some(text.trim().chars().take(LINE_CHARS).collect()),
                        });
                        Ok(!walk.over())
                    }),
                );
                WalkState::Continue
            })
        });
        let mut matches = found.into_inner().unwrap_or_else(PoisonError::into_inner);
        matches.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        Ok(Found {
            matches,
            more: !whole.into_inner(),
        })
    }
}

/// Set when nobody waits for a search any more.
#[derive(Clone, Default)]
pub struct Gone(Stop);

impl Gone {
    /// Sets it when the returned guard goes.
    pub fn on_drop(&self) -> impl Drop + Send + use<> {
        disk::StopOnDrop(self.0.clone())
    }
}

/// A found path relative to the searched folder, with `/`.
fn below(folder: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(folder).ok()?;
    let parts: Vec<&str> = rest.iter().map(OsStr::to_str).collect::<Option<_>>()?;
    Some(parts.join("/"))
}

fn look(at: &Path, name: &str) -> io::Result<Entry> {
    let own = fs::symlink_metadata(at)?;
    let link = own.file_type().is_symlink();
    // A link that leads nowhere is still there to be renamed or deleted.
    let meta = if link {
        fs::metadata(at).unwrap_or_else(|_| own.clone())
    } else {
        own.clone()
    };
    Ok(Entry {
        name: name.to_string(),
        folder: meta.is_dir(),
        link,
        hidden: name.starts_with('.') || hidden_by_windows(&own),
        size: if meta.is_file() { meta.len() } else { 0 },
        modified_ms: modified(&meta),
    })
}

#[cfg(windows)]
fn hidden_by_windows(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
    meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn hidden_by_windows(_: &Metadata) -> bool {
    false
}

fn modified(meta: &Metadata) -> u64 {
    meta.modified().map_or(0, millis)
}

fn millis(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

fn now_ms() -> u64 {
    millis(SystemTime::now())
}

fn stamp(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Whether this account may write the file. Opening it changes nothing.
fn writable(at: &Path) -> bool {
    OpenOptions::new().write(true).open(at).is_ok()
}

fn name_of(path: &Path) -> &OsStr {
    path.file_name().unwrap_or_default()
}

/// Whether this system takes the name, before it is asked.
fn name_fits(name: &str) -> Result<()> {
    if name.trim().is_empty() || matches!(name, "." | "..") {
        return Err(FilesError::Refused("Give it a name.".into()));
    }
    if name.len() > 255 {
        return Err(FilesError::Refused("This name is too long.".into()));
    }
    let bad = |c: char| c == '/' || c.is_control() || cfg!(windows) && r#"<>:"|?*\\"#.contains(c);
    if let Some(c) = name.chars().find(|c| bad(*c)) {
        return Err(FilesError::Refused(if c.is_control() {
            "A name cannot have a line break in it.".into()
        } else if c == '/' {
            "A name cannot have / in it.".into()
        } else {
            format!("Windows does not allow {c} in a name.")
        }));
    }
    if cfg!(windows) && name.ends_with([' ', '.']) {
        return Err(FilesError::Refused(
            "Windows does not allow a name that ends in a space or a dot.".into(),
        ));
    }
    Ok(())
}

/// `name` in `folder`, or `name 2`, `name 3` and so on when it is taken.
fn free_name(folder: &Path, name: &OsStr) -> PathBuf {
    let first = folder.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let whole = Path::new(name);
    let stem = whole.file_stem().unwrap_or(name).to_string_lossy();
    let end = whole
        .extension()
        .map_or(String::new(), |end| format!(".{}", end.to_string_lossy()));
    let mut n = 2_u32;
    loop {
        let next = folder.join(format!("{stem} {n}{end}"));
        if fs::symlink_metadata(&next).is_err() {
            return next;
        }
        n += 1;
    }
}

fn refuse_into_itself(at: &Path, into: &Path) -> Result<()> {
    if disk::key(&real(into)).starts_with(disk::key(at)) {
        return Err(FilesError::Refused(
            "A folder cannot go into itself.".into(),
        ));
    }
    Ok(())
}

/// Moves one thing, by copying it where the two disks differ. The original goes
/// only when the copy is whole.
fn shift(at: &Path, goes: &Path, progress: &Progress) -> Result<()> {
    match fs::rename(at, goes) {
        Ok(()) => {
            progress.files.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copy_whole(at, goes, progress)?;
            erase(at).map_err(|e| failed(at, &e))
        }
        Err(e) => Err(failed(at, &e)),
    }
}

/// A copy that does not get to its end leaves nothing, except where something
/// came to have the name meanwhile: that is not the copy's.
fn copy_whole(at: &Path, goes: &Path, progress: &Progress) -> Result<()> {
    copy_all(at, goes, progress).inspect_err(|e| {
        if !matches!(e, FilesError::Exists(_)) {
            remove(goes);
        }
    })
}

fn copy_all(at: &Path, goes: &Path, progress: &Progress) -> Result<()> {
    progress.go_on()?;
    let meta = fs::symlink_metadata(at).map_err(|e| failed(at, &e))?;
    if meta.file_type().is_symlink() {
        return copy_link(at, goes).map_err(|e| failed(at, &e));
    }
    if meta.is_dir() {
        fs::create_dir(goes).map_err(|e| failed(goes, &e))?;
        for entry in fs::read_dir(at).map_err(|e| failed(at, &e))? {
            let entry = entry.map_err(|e| failed(at, &e))?;
            copy_all(&entry.path(), &goes.join(entry.file_name()), progress)?;
        }
        // Last: a folder nobody may write into could not be filled.
        let _ = fs::set_permissions(goes, meta.permissions());
        return Ok(());
    }
    if !meta.is_file() {
        // A socket or a device has nothing to copy.
        return Ok(());
    }
    copy_file(at, goes, &meta, progress)
}

fn copy_file(at: &Path, goes: &Path, meta: &Metadata, progress: &Progress) -> Result<()> {
    let mut from = File::open(at).map_err(|e| failed(at, &e))?;
    let mut to = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(goes)
        .map_err(|e| failed(goes, &e))?;
    let mut room = vec![0_u8; PART];
    loop {
        progress.go_on()?;
        let read = from.read(&mut room).map_err(|e| failed(at, &e))?;
        if read == 0 {
            break;
        }
        to.write_all(&room[..read]).map_err(|e| failed(goes, &e))?;
        progress.bytes.fetch_add(read as u64, Ordering::Relaxed);
    }
    if let Ok(time) = meta.modified() {
        let _ = to.set_modified(time);
    }
    drop(to);
    let _ = fs::set_permissions(goes, meta.permissions());
    progress.files.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

#[cfg(unix)]
fn copy_link(at: &Path, goes: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(at)?, goes)
}

#[cfg(windows)]
fn copy_link(at: &Path, goes: &Path) -> io::Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let target = fs::read_link(at)?;
    if at.is_dir() {
        symlink_dir(target, goes)
    } else {
        symlink_file(target, goes)
    }
}

/// Deletes a file, a link itself, or a folder with all that is in it.
fn erase(at: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(at)?;
    if meta.is_dir() {
        return fs::remove_dir_all(at);
    }
    // On Windows a link to a folder is deleted as a folder.
    fs::remove_file(at).or_else(|e| {
        if cfg!(windows) && meta.file_type().is_symlink() {
            fs::remove_dir(at)
        } else {
            Err(e)
        }
    })
}

fn remove(at: &Path) {
    let _ = erase(at);
}

fn private_dir(at: &Path) -> io::Result<()> {
    let mut make = fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        make.mode(0o700);
    }
    make.create(at)
}

/// The bin of the disk that holds `at`: in the highest folder of that disk that
/// this account may write into, so a move into it is only a rename.
fn bin_on_the_disk_of(at: &Path) -> Option<PathBuf> {
    let disk = identity(at.parent()?)?.0;
    let mut same: Vec<&Path> = at
        .ancestors()
        .skip(1)
        .take_while(|dir| identity(dir).is_some_and(|id| id.0 == disk))
        .collect();
    same.reverse();
    same.into_iter()
        .map(|dir| dir.join(BIN_NAME))
        .find(|bin| private_dir(bin).is_ok() && writable_dir(bin))
}

fn writable_dir(dir: &Path) -> bool {
    let probe = dir.join(uuid::Uuid::new_v4().simple().to_string());
    fs::create_dir(&probe)
        .and_then(|()| fs::remove_dir(&probe))
        .is_ok()
}

/// Where the parts of an upload wait, beside the file they become.
fn part_of(at: &Path, id: &str) -> Result<PathBuf> {
    let plain = !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !plain {
        return Err(FilesError::Refused("This upload has no id.".into()));
    }
    let folder = at.parent().unwrap_or(at);
    Ok(folder.join(format!(".{id}{PART_END}")))
}

fn clear_old_part(part: &Path) {
    let at = fs::metadata(part).and_then(|meta| meta.modified());
    if at.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > PART_KEPT)) {
        let _ = fs::remove_file(part);
    }
}

/// A CR that ends a line on its own. An editor would not give it back.
fn lone_cr(text: &str) -> bool {
    text.bytes().filter(|b| *b == b'\r').count() != text.matches("\r\n").count()
}

/// `text`, which an editor gave back with LF alone, with the line ends of
/// `before`: the lines at both ends that stayed keep their own, and the rest
/// get the file's usual.
fn with_line_ends(before: &str, text: &str) -> String {
    if !before.contains("\r\n") || text.contains('\r') {
        return text.to_string();
    }
    let crlf = Lf::new(before).mostly_crlf();
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = text.split_inclusive('\n').collect();
    let same = |(a, b): &(&&str, &&str)| match a.strip_suffix("\r\n") {
        Some(line) => b.strip_suffix('\n') == Some(line),
        None => a == b,
    };
    let head = old.iter().zip(&new).take_while(same).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(same)
        .count();
    let mut out = old[..head].concat();
    for line in &new[head..new.len() - tail] {
        match line.strip_suffix('\n') {
            Some(line) if crlf => out.extend([line, "\r\n"]),
            _ => out.push_str(line),
        }
    }
    out.push_str(&old[old.len() - tail..].concat());
    out
}

#[cfg(windows)]
fn disks() -> Vec<Place> {
    (b'A'..=b'Z')
        .map(|letter| format!("{}:\\", letter as char))
        .filter(|disk| Path::new(disk).is_dir())
        .map(|disk| Place {
            name: disk.trim_end_matches('\\').to_string(),
            path: disk,
            kind: "disk",
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn disks() -> Vec<Place> {
    let mut disks = vec![Place {
        name: "This Mac".into(),
        path: "/".into(),
        kind: "disk",
    }];
    // The disk it runs from is there as a link to `/`.
    let volumes = fs::read_dir("/Volumes").into_iter().flatten().flatten();
    disks.extend(
        volumes
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| Place {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: show(&entry.path()),
                kind: "disk",
            }),
    );
    disks
}

#[cfg(not(any(windows, target_os = "macos")))]
fn disks() -> Vec<Place> {
    let mut disks = vec![Place {
        name: "All files".into(),
        path: "/".into(),
        kind: "disk",
    }];
    // Disks people add are mounted here; the rest of the list is the system's.
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut seen = HashSet::new();
    for mount in mounts.lines().filter_map(|line| line.split(' ').nth(1)) {
        let path = mount.replace("\\040", " ");
        let added = [
            "/mnt/",
            "/media/",
            "/run/media/",
            "/data",
            "/srv/",
            "/Volumes/",
        ];
        if added.iter().any(|start| path.starts_with(start)) && seen.insert(path.clone()) {
            disks.push(Place {
                name: path.rsplit('/').next().unwrap_or(&path).to_string(),
                path,
                kind: "disk",
            });
        }
    }
    disks
}

#[cfg(test)]
#[path = "manage_tests.rs"]
mod tests;
