//! Real paths, folders that stay closed, and safe writes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::paths::show;

/// Set when nobody waits for the answer any more.
#[derive(Clone, Default)]
pub(crate) struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Sets its [`Stop`] when dropped, as when a call is cancelled.
pub(crate) struct StopOnDrop(pub Stop);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.set();
    }
}

/// Where a path really is, with links followed. Works for files that do not
/// exist yet: the part that does is resolved, and the rest is kept.
pub(crate) fn real(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    // As many links in a row as Linux follows.
    for _ in 0..40 {
        if let Ok(real) = fs::canonicalize(&path) {
            return real;
        }
        match (fs::read_link(&path), path.parent()) {
            (Ok(target), Some(parent)) => path = parent.join(target),
            _ => break,
        }
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path,
    }
}

/// A real path in the form used to compare files: one spelling per file.
pub(crate) fn key(real: &Path) -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        PathBuf::from(show(real).to_lowercase())
    } else {
        real.to_path_buf()
    }
}

/// Folders the tools do not open.
#[derive(Clone)]
pub(crate) struct Fence {
    private: Vec<PathBuf>,
    allowed: PathBuf,
}

impl Fence {
    /// Looks at the disk, so a folder made or moved later is still covered.
    pub fn new(private: &[PathBuf], allowed: &Path) -> Self {
        Self {
            private: private.iter().map(|dir| key(&real(dir))).collect(),
            allowed: key(&real(allowed)),
        }
    }

    pub fn hides(&self, real: &Path) -> bool {
        let key = key(real);
        self.private.iter().any(|dir| key.starts_with(dir)) && !key.starts_with(&self.allowed)
    }

    /// Whether a walk from `root` could meet a private folder at all.
    pub fn matters_below(&self, root: &Path) -> bool {
        let root = key(root);
        self.private.iter().any(|dir| dir.starts_with(&root))
    }

    /// The real path, or why the tools do not open it.
    pub fn open(&self, path: &Path) -> Result<PathBuf, String> {
        #[cfg(windows)]
        refuse_odd_names(path)?;
        let real = real(path);
        if self.hides(&real) {
            return Err(format!(
                "{} is in a folder that holds this computer's sign-in keys. File tools do not open it.",
                show(path)
            ));
        }
        Ok(real)
    }
}

/// Names that open a device or a hidden stream instead of a file.
#[cfg(windows)]
fn refuse_odd_names(path: &Path) -> Result<(), String> {
    for part in path.components() {
        let std::path::Component::Normal(name) = part else {
            continue;
        };
        let name = name.to_string_lossy();
        if name.contains(':') {
            return Err(format!(
                "{} has a ':' in a name, which Windows does not allow.",
                show(path)
            ));
        }
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let port = stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
        if port || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
            return Err(format!(
                "{} names a Windows device, not a file.",
                show(path)
            ));
        }
    }
    Ok(())
}

/// What went wrong with a file, in words the agent can use.
pub(super) fn explain(path: &Path, error: &io::Error) -> String {
    let path = show(path);
    if busy(error) {
        return format!(
            "{path} is in use by another program. Try again in a moment, or ask the user to close it."
        );
    }
    match error.kind() {
        ErrorKind::NotFound => format!("{path} does not exist."),
        ErrorKind::PermissionDenied => {
            format!("The user's account is not allowed to do this with {path}: {error}.")
        }
        ErrorKind::StorageFull => format!("The disk is full, so {path} was not written."),
        _ => format!("{path}: {error}."),
    }
}

/// Windows: another program holds the file.
fn busy(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

/// Puts `bytes` in the file at a real path, all or nothing where the system
/// allows it. Mode, attributes and owner stay as they were.
pub(super) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_with(path, bytes, |from, to| fs::rename(from, to))
}

fn write_with(
    path: &Path,
    bytes: &[u8],
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "not a file name"))?;
    let exists = path.exists();
    if exists {
        // A rename would get past a read-only file, so ask first.
        patiently(|| OpenOptions::new().write(true).open(path))?;
    } else {
        fs::create_dir_all(parent)?;
    }
    let temp = Temp(parent.join(format!(".{}.tmp", uuid::Uuid::new_v4().simple())));
    match fill(&temp.0, path, exists, bytes) {
        Ok(true) => {}
        Ok(false) => return in_place(path, bytes),
        // A folder that takes no new files can still hold a writable one.
        Err(error) if exists && error.kind() == ErrorKind::PermissionDenied => {
            return in_place(path, bytes);
        }
        Err(error) => return Err(error),
    }
    if !exists && path.exists() {
        return Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "something else created it just now",
        ));
    }
    match patiently(|| rename(&temp.0, path)) {
        Err(error) if exists && (busy(&error) || error.kind() == ErrorKind::PermissionDenied) => {
            in_place(path, bytes)
        }
        other => other,
    }
}

/// Fills the temp file. False when it cannot stand in for the original.
fn fill(temp: &Path, path: &Path, exists: bool, bytes: &[u8]) -> io::Result<bool> {
    let mut file = if exists {
        // Copying first brings mode, attributes and extended data along.
        fs::copy(path, temp)?;
        if !same_owner(path, temp)? {
            return Ok(false);
        }
        OpenOptions::new().write(true).truncate(true).open(temp)?
    } else {
        OpenOptions::new().write(true).create_new(true).open(temp)?
    };
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(true)
}

#[cfg(unix)]
fn same_owner(a: &Path, b: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (fs::metadata(a)?, fs::metadata(b)?);
    Ok(a.uid() == b.uid() && a.gid() == b.gid())
}

#[cfg(not(unix))]
fn same_owner(_: &Path, _: &Path) -> io::Result<bool> {
    Ok(true)
}

/// Editors, indexers and virus scanners hold files for a moment on Windows.
fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match act() {
            Err(error)
                if tries < 8
                    && (busy(&error)
                        || cfg!(windows) && error.kind() == ErrorKind::PermissionDenied) =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            other => return other,
        }
    }
}

/// Writes over the file itself. If that fails half way, the old bytes go back.
fn in_place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let before = fs::read(path)?;
    let put = |bytes: &[u8]| -> io::Result<()> {
        let mut file: File = OpenOptions::new().write(true).open(path)?;
        file.write_all(bytes)?;
        file.set_len(bytes.len() as u64)?;
        file.sync_all()
    };
    put(bytes).inspect_err(|_| {
        let _ = put(&before);
    })
}

/// A temp file that is gone when the write is over, whatever happened.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        // Missing after a successful rename, which is the usual case.
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_refused_rename_falls_back_to_writing_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "a longer first text").unwrap();
        write_with(&file, b"short", |_, _| {
            Err(ErrorKind::PermissionDenied.into())
        })
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"short");
        assert_eq!(names(dir.path()), ["a.txt"]);
    }

    #[test]
    fn a_failed_write_leaves_the_file_and_no_litter() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "old").unwrap();
        let broken = write_with(&file, b"new", |_, _| Err(ErrorKind::StorageFull.into()));
        assert!(broken.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(names(dir.path()), ["a.txt"]);
    }

    #[test]
    fn a_read_only_file_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "old").unwrap();
        let mut mode = fs::metadata(&file).unwrap().permissions();
        let writable = mode.clone();
        mode.set_readonly(true);
        fs::set_permissions(&file, mode).unwrap();
        let refused = write(&file, b"new");
        fs::set_permissions(&file, writable).unwrap();
        assert!(refused.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(names(dir.path()), ["a.txt"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_without_delete_sharing_is_still_written() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "old").unwrap();
        // Others may read and write it, but not rename over it.
        let holder = OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&file)
            .unwrap();
        write(&file, b"new").unwrap();
        drop(holder);
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(names(dir.path()), ["a.txt"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_is_reported_as_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "old").unwrap();
        let holder = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        let error = write(&file, b"new").unwrap_err();
        drop(holder);
        assert!(explain(&file, &error).contains("in use by another program"));
        assert_eq!(fs::read(&file).unwrap(), b"old");
    }

    #[cfg(windows)]
    #[test]
    fn hidden_files_stay_hidden() {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .attributes(2)
            .open(&file);
        drop(made.unwrap());
        write(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::metadata(&file).unwrap().file_attributes() & 2, 2);
    }

    #[cfg(unix)]
    #[test]
    fn mode_and_links_are_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("run.sh");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink("run.sh", &link).unwrap();
        write(&real(&link), b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o750
        );

        let dangling = dir.path().join("dangling");
        std::os::unix::fs::symlink("later.txt", &dangling).unwrap();
        assert_eq!(real(&dangling), real(dir.path()).join("later.txt"));
    }
}
