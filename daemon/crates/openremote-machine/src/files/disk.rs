//! Real paths, folders that stay closed, and safe writes.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6, ToSocketAddrs};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::native::{identity, same_access};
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

/// The server in a network path.
fn server(real: &Path) -> Option<String> {
    match real.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => {
                Some(server.to_string_lossy().to_lowercase())
            }
            _ => None,
        },
        _ => None,
    }
}

/// Whether a real path can still be another name for a folder: a network
/// share on Windows, a mount elsewhere.
fn has_other_names(real: &Path) -> bool {
    cfg!(unix) || server(real).is_some()
}

/// Whether a server's name or address is this computer's own.
fn is_this_computer(server: &str) -> bool {
    // A web share may carry a port, as in `server@SSL@443`.
    let server = server.split('@').next().unwrap_or(server);
    let server = server.trim_end_matches('.').to_ascii_lowercase();
    // Linux on this computer has files of its own.
    if server.is_empty() || matches!(server.as_str(), "wsl$" | "wsl.localhost") {
        return false;
    }
    if server == "localhost" || server.ends_with(".localhost") {
        return true;
    }
    if let Some(literal) = server.strip_suffix(".ipv6-literal.net") {
        // `fe80--1s4` stands for `fe80::1%4`.
        let (address, scope) = literal.split_once('s').unwrap_or((literal, "0"));
        let address = address.replace('-', ":").parse::<Ipv6Addr>();
        return address.is_ok_and(|address| {
            is_own(SocketAddrV6::new(address, 0, 0, scope.parse().unwrap_or(0)).into())
        });
    }
    (server.as_str(), 0)
        .to_socket_addrs()
        .is_ok_and(|mut found| found.any(is_own))
}

fn is_own(address: SocketAddr) -> bool {
    let ip = address.ip().to_canonical();
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    // The system lets a socket take only an address of this computer. Nothing
    // listens on it.
    let socket = match address.ip() {
        IpAddr::V4(_) => tokio::net::TcpSocket::new_v4(),
        IpAddr::V6(_) => tokio::net::TcpSocket::new_v6(),
    };
    socket.is_ok_and(|socket| socket.bind(address).is_ok())
}

/// Folders the tools do not open.
#[derive(Clone)]
pub(crate) struct Fence {
    private: Vec<PathBuf>,
    allowed: PathBuf,
    /// The same folders, known whatever name leads to them.
    private_ids: Vec<(u64, u64)>,
    allowed_id: Option<(u64, u64)>,
    known: Arc<Known>,
}

/// What was looked up already. A fence lasts one call, so it stays true.
#[derive(Default)]
struct Known {
    folders: Mutex<HashMap<PathBuf, bool>>,
    servers: Mutex<HashMap<String, bool>>,
}

impl Fence {
    /// Looks at the disk, so a folder made or moved later is still covered.
    pub fn new(private: &[PathBuf], allowed: &Path) -> Self {
        Self {
            private: private.iter().map(|dir| key(&real(dir))).collect(),
            allowed: key(&real(allowed)),
            private_ids: private.iter().filter_map(|dir| identity(dir)).collect(),
            allowed_id: identity(allowed),
            known: Arc::default(),
        }
    }

    pub fn hides(&self, real: &Path) -> bool {
        let key = key(real);
        if self.private.is_empty() || key.starts_with(&self.allowed) {
            return false;
        }
        self.private.iter().any(|dir| key.starts_with(dir))
            || self.is_own_share(real)
            || has_other_names(real) && self.is_same_folder(real)
    }

    /// A share of this computer can hold a private folder under any name, and
    /// not every server tells which folder it really is.
    fn is_own_share(&self, real: &Path) -> bool {
        let Some(server) = server(real) else {
            return false;
        };
        let servers = || {
            let servers = &self.known.servers;
            servers.lock().unwrap_or_else(PoisonError::into_inner)
        };
        let known = servers().get(&server).copied();
        known.unwrap_or_else(|| {
            let own = is_this_computer(&server);
            servers().insert(server, own);
            own
        })
    }

    /// Whether a private folder is on the way to `real` under another name.
    fn is_same_folder(&self, real: &Path) -> bool {
        let folders = || {
            let folders = &self.known.folders;
            folders.lock().unwrap_or_else(PoisonError::into_inner)
        };
        let mut hidden = false;
        let mut looked = Vec::new();
        for dir in real.ancestors() {
            let known = folders().get(dir).copied();
            if let Some(known) = known {
                hidden = known;
                break;
            }
            looked.push(dir.to_path_buf());
            let Some(id) = identity(dir) else {
                continue;
            };
            hidden = self.private_ids.contains(&id);
            if hidden || self.allowed_id == Some(id) {
                break;
            }
        }
        folders().extend(looked.into_iter().map(|dir| (dir, hidden)));
        hidden
    }

    /// Whether a private folder is at `real` or somewhere in it.
    pub fn has_private(&self, real: &Path) -> bool {
        let at = key(real);
        self.private.iter().any(|dir| dir.starts_with(&at))
    }

    /// Whether a walk from `root` could meet a private folder at all.
    pub fn matters_below(&self, root: &Path) -> bool {
        let below = key(root);
        self.private
            .iter()
            .any(|dir| has_other_names(root) || dir.starts_with(&below))
    }

    /// The real path, or why the tools do not open it.
    pub fn open(&self, path: &Path) -> Result<PathBuf, String> {
        #[cfg(windows)]
        refuse_odd_names(path)?;
        let real = real(path);
        if !self.private.is_empty() && self.is_own_share(&real) {
            return Err(format!(
                "{} goes to this computer through the network. Give the path on its own drive instead, such as C:\\Users.",
                show(path)
            ));
        }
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
        let Component::Normal(name) = part else {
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
pub(super) fn busy(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

/// Puts `bytes` in the file at a real path, all or nothing where the system
/// allows it. Permissions and attributes stay as they were, and on Unix the
/// owner.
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
        // Before the text is in it, so nobody else can read it there.
        if !same_access(path, temp)? {
            return Ok(false);
        }
        // Copying first brings mode, attributes and extended data along.
        patiently(|| fs::copy(path, temp))?;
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

    #[test]
    fn a_private_folder_is_known_under_another_name() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        let logs = private.join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::create_dir(dir.path().join("open")).unwrap();
        fs::write(private.join("token"), "x").unwrap();
        let mut fence = Fence::new(std::slice::from_ref(&private), &logs);
        // As if these paths came through a mount: the names do not match.
        fence.private = vec![PathBuf::from("elsewhere")];
        fence.allowed = PathBuf::from("elsewhere/logs");
        for _ in 0..2 {
            assert!(fence.is_same_folder(&private));
            assert!(fence.is_same_folder(&private.join("token")));
            assert!(fence.is_same_folder(&private.join("not/there/yet")));
            assert!(!fence.is_same_folder(&logs.join("1.log")));
            assert!(!fence.is_same_folder(&dir.path().join("open/a.txt")));
        }
    }

    #[test]
    fn this_computer_is_known_by_every_name() {
        for name in [
            "localhost",
            "LOCALHOST.",
            "localhost@80",
            "127.0.0.1",
            "127.1.2.3",
            "0--1.ipv6-literal.net",
        ] {
            assert!(is_this_computer(name), "{name}");
        }
        // The last two are addresses set aside for examples.
        for name in [
            "",
            "wsl$",
            "wsl.localhost",
            "192.0.2.7",
            "2001-db8--7.ipv6-literal.net",
        ] {
            assert!(!is_this_computer(name), "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_share_of_this_computer_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private");
        fs::create_dir(&private).unwrap();
        fs::write(private.join("token"), "x").unwrap();
        let fence = Fence::new(std::slice::from_ref(&private), &private.join("logs"));
        let local = show(&real(&private.join("token")));
        let share = local.replacen(':', "$", 1);
        // Closed whether or not this account may open the share.
        for server in ["localhost", "127.0.0.1", "LocalHost."] {
            for start in [r"\\", r"\\?\UNC\"] {
                let path = PathBuf::from(format!(r"{start}{server}\{share}"));
                assert!(fence.hides(&path), "{}", path.display());
                assert!(fence.matters_below(&path));
                let why = fence.open(&path).unwrap_err();
                assert!(why.contains("through the network"), "{why}");
            }
        }
        // Where the share opens, the folder itself is known too.
        let path = PathBuf::from(format!(r"\\localhost\{share}"));
        if identity(&path).is_some() {
            assert!(fence.is_same_folder(&path));
        }
        // With nothing to protect, shares stay open.
        assert!(!Fence::new(&[], Path::new("none")).hides(&path));
    }

    #[cfg(windows)]
    #[test]
    fn a_file_keeps_its_own_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("secrets.env");
        fs::write(&file, "old").unwrap();
        let icacls = |args: &[&str]| {
            let output = std::process::Command::new("icacls")
                .arg(&file)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        // Everyone, by number, as the name differs between languages.
        icacls(&["/inheritance:r", "/grant:r", "*S-1-1-0:F"]);
        let before = icacls(&[]);
        assert!(!before.contains("(I)"), "{before}");

        // The permissions are there before any text is.
        let temp = Temp(dir.path().join("temp"));
        assert!(same_access(&file, &temp.0).unwrap());
        assert_eq!(fs::read(&temp.0).unwrap(), b"");
        drop(temp);

        // Through the rename, not by writing over the file itself.
        let renamed = AtomicBool::new(false);
        write_with(&file, b"new", |from, to| {
            renamed.store(true, Ordering::Relaxed);
            fs::rename(from, to)
        })
        .unwrap();
        assert!(renamed.into_inner());
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(icacls(&[]), before);
        assert_eq!(names(dir.path()), ["secrets.env"]);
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
