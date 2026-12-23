//! Files dropped on the island. A path is taken only if a real drop (or the
//! shell's own file dialog) delivered it, is copied into a private inbox, and is
//! known to the page by a token from then on. This is the boundary that keeps a
//! page script from reading any file the user can.

use std::collections::HashMap;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const VALID_FOR: Duration = Duration::from_secs(120);
const MAX_PENDING: usize = 64;
const KEEP_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Why a file was not taken. The page words each one.
pub(crate) const NOT_DROPPED: &str = "not-dropped";
pub(crate) const FOLDER: &str = "folder";
pub(crate) const UNREADABLE: &str = "unreadable";
pub(crate) const NOT_COPIED: &str = "not-copied";
pub(crate) const GONE: &str = "gone";
pub(crate) const TOO_LARGE: &str = "too-large";

struct Queued {
    chat: String,
    token: String,
    /// The webview the chat was brought up in.
    to: String,
}

#[derive(Default)]
pub(crate) struct Inbox {
    allowed: Vec<(PathBuf, Instant)>,
    issued: HashMap<String, PathBuf>,
    /// Copies waiting for a chat's composer to collect them.
    queued: Vec<Queued>,
}

impl Inbox {
    pub(crate) fn allow(&mut self, paths: impl IntoIterator<Item = PathBuf>, now: Instant) {
        self.expire(now);
        self.allowed
            .extend(paths.into_iter().map(|path| (path, now)));
        let excess = self.allowed.len().saturating_sub(MAX_PENDING);
        self.allowed.drain(..excess);
    }

    fn expire(&mut self, now: Instant) {
        self.allowed
            .retain(|(_, at)| now.saturating_duration_since(*at) < VALID_FOR);
    }

    /// True once for a path that was delivered in the last two minutes.
    pub(crate) fn claim(&mut self, path: &Path, now: Instant) -> bool {
        self.expire(now);
        let at = self.allowed.iter().position(|(allowed, _)| allowed == path);
        at.map(|at| self.allowed.remove(at)).is_some()
    }

    pub(crate) fn issue(&mut self, copy: PathBuf) -> String {
        // Each `RandomState` is keyed afresh from the system's randomness.
        let word = || {
            std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish()
        };
        let token = format!("{:016x}{:016x}", word(), word());
        self.issued.insert(token.clone(), copy);
        token
    }

    /// The copy behind a token issued this run, while it is still there.
    pub(crate) fn path(&self, token: &str) -> Result<PathBuf, &'static str> {
        self.issued
            .get(token)
            .filter(|path| path.is_file())
            .cloned()
            .ok_or(GONE)
    }

    pub(crate) fn queue(&mut self, chat: &str, token: &str, to: &str) -> Result<(), &'static str> {
        self.path(token)?;
        self.queued.push(Queued {
            chat: chat.to_owned(),
            token: token.to_owned(),
            to: to.to_owned(),
        });
        Ok(())
    }

    /// The copies waiting for a chat, each handed out once, to the webview
    /// they were meant for: the console may hold the same chat behind a window
    /// of its own. `gone` says a meant-for webview is no longer there.
    pub(crate) fn collect(
        &mut self,
        chat: &str,
        caller: &str,
        gone: impl Fn(&str) -> bool,
    ) -> Vec<PathBuf> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queued)
            .into_iter()
            .partition(|held| held.chat == chat && (held.to == caller || gone(&held.to)));
        self.queued = rest;
        mine.iter()
            .filter_map(|held| self.path(&held.token).ok())
            .collect()
    }
}

/// The bytes of a copy, up to `limit`.
pub(crate) fn read(path: &Path, limit: u64) -> Result<Vec<u8>, &'static str> {
    let size = std::fs::metadata(path).map_err(|_| GONE)?.len();
    if size > limit {
        return Err(TOO_LARGE);
    }
    std::fs::read(path).map_err(|_| UNREADABLE)
}

pub(crate) fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned())
}

/// Copies `source` into `dir` under its own name, or "name (2).ext" and on;
/// nothing there is ever written over. Answers the copy and its size.
pub(crate) fn copy_in(source: &Path, dir: &Path) -> Result<(PathBuf, u64), &'static str> {
    let meta = std::fs::metadata(source).map_err(|_| UNREADABLE)?;
    if meta.is_dir() {
        return Err(FOLDER);
    }
    let mut from = File::open(source).map_err(|_| UNREADABLE)?;
    std::fs::create_dir_all(dir).map_err(|_| NOT_COPIED)?;
    sweep(dir, SystemTime::now());
    let name = Path::new(source.file_name().ok_or(UNREADABLE)?);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name
        .extension()
        .map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy()));
    for i in 1..1000 {
        let copy = if i == 1 {
            dir.join(name)
        } else {
            dir.join(format!("{stem} ({i}){extension}"))
        };
        match File::options().write(true).create_new(true).open(&copy) {
            Ok(mut to) => {
                let size = io::copy(&mut from, &mut to).map_err(|_| NOT_COPIED)?;
                // The inbox ages from when the copy landed, not the original.
                let _ = to.set_modified(SystemTime::now());
                return Ok((copy, size));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(NOT_COPIED),
        }
    }
    Err(NOT_COPIED)
}

/// Removes copies older than a week.
fn sweep(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > KEEP_FOR));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rma-inbox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_dropped_path_is_taken_once_and_for_two_minutes() {
        let mut inbox = Inbox::default();
        let (now, path) = (Instant::now(), PathBuf::from("a.txt"));
        assert!(!inbox.claim(&path, now), "never dropped");
        inbox.allow([path.clone()], now);
        assert!(inbox.claim(&path, now));
        assert!(!inbox.claim(&path, now), "good once");
        inbox.allow([path.clone()], now);
        assert!(!inbox.claim(&path, now + VALID_FOR));
    }

    #[test]
    fn the_oldest_waiting_path_is_dropped_past_sixty_four() {
        let mut inbox = Inbox::default();
        let now = Instant::now();
        inbox.allow((0..70).map(|i| PathBuf::from(format!("f{i}"))), now);
        assert!(!inbox.claim(Path::new("f5"), now));
        assert!(inbox.claim(Path::new("f6"), now));
    }

    #[test]
    fn a_copy_never_overwrites_and_a_folder_is_refused() {
        let dir = scratch("copy");
        let source = dir.join("note.txt");
        let inbox = dir.join("inbox");
        std::fs::write(&source, b"one").unwrap();
        let (first, size) = copy_in(&source, &inbox).unwrap();
        std::fs::write(&source, b"two").unwrap();
        let (second, _) = copy_in(&source, &inbox).unwrap();
        assert_eq!((name_of(&first), size), ("note.txt".into(), 3));
        assert_eq!(name_of(&second), "note (2).txt");
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(copy_in(&dir, &inbox), Err(FOLDER));
        assert_eq!(copy_in(&dir.join("none"), &inbox), Err(UNREADABLE));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_copy_is_young_and_only_week_old_copies_are_swept() {
        let dir = scratch("sweep");
        let source = dir.join("ancient.txt");
        std::fs::write(&source, b"old").unwrap();
        let long_ago = SystemTime::now() - KEEP_FOR - Duration::from_secs(3600);
        let file = File::options().write(true).open(&source).unwrap();
        file.set_modified(long_ago).unwrap();
        drop(file);
        let inbox = dir.join("inbox");
        let (copy, _) = copy_in(&source, &inbox).unwrap();
        sweep(&inbox, SystemTime::now());
        assert!(copy.exists(), "a copy made now is not a week old");
        sweep(
            &inbox,
            SystemTime::now() + KEEP_FOR + Duration::from_secs(60),
        );
        assert!(!copy.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_token_reads_its_own_copy_and_a_queued_one_is_collected_once() {
        let dir = scratch("token");
        let path = dir.join("a.txt");
        std::fs::write(&path, b"hello").unwrap();
        let mut inbox = Inbox::default();
        let token = inbox.issue(path.clone());
        assert_ne!(token, inbox.issue(path.clone()));
        assert_eq!(inbox.path("made-up"), Err(GONE));
        assert_eq!(inbox.queue("chat", "made-up", "main"), Err(GONE));
        assert_eq!(read(&inbox.path(&token).unwrap(), 5).unwrap(), b"hello");
        assert_eq!(read(&path, 4), Err(TOO_LARGE));
        inbox.queue("chat", &token, "main").unwrap();
        assert!(inbox.collect("other", "main", |_| false).is_empty());
        assert_eq!(inbox.collect("chat", "main", |_| false), [path]);
        assert!(inbox.collect("chat", "main", |_| false).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_queued_copy_waits_for_the_window_it_was_meant_for_while_that_window_lives() {
        let dir = scratch("window");
        let path = dir.join("a.txt");
        std::fs::write(&path, b"hello").unwrap();
        let mut inbox = Inbox::default();
        let token = inbox.issue(path.clone());
        inbox.queue("chat", &token, "chat-win-1").unwrap();
        assert!(inbox.collect("chat", "main", |_| false).is_empty());
        assert_eq!(
            inbox.collect("chat", "chat-win-1", |_| false),
            std::slice::from_ref(&path)
        );
        // Closed before it took the file: whoever shows the chat next gets it.
        inbox.queue("chat", &token, "chat-win-1").unwrap();
        assert_eq!(
            inbox.collect("chat", "main", |to| to == "chat-win-1"),
            [path]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
