//! Files only this user may read: the bearer token, the store's state (it
//! holds webhook keys), and Cloud mode's device keys and credentials.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Writes `bytes` to `path` atomically (temp file, fsync, rename), readable
/// only by this user on Unix. On Windows the profile directory's own
/// permissions already keep other users out.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp: OsString = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    while_held(|| write_synced(&tmp, bytes))?;
    // The mode is only set when the file is created; a temp file left
    // behind by an older build keeps its old mode otherwise.
    restrict(&tmp)?;
    while_held(|| fs::rename(&tmp, path))
}

fn write_synced(tmp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(tmp)?;
        file.write_all(bytes)?;
        file.sync_all()
    }
}

/// Runs `step` again for about a third of a second while Windows says that
/// another program has the file open. A virus scanner, a backup or an indexer
/// opens a file for a moment right after it was written.
fn while_held(mut step: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut wait = std::time::Duration::from_millis(10);
    loop {
        match step() {
            Err(e) if held_elsewhere(&e) && wait.as_millis() <= 160 => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            done => return done,
        }
    }
}

/// Access denied, a sharing violation or a lock violation.
#[cfg(windows)]
fn held_elsewhere(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

#[cfg(not(windows))]
fn held_elsewhere(_: &std::io::Error) -> bool {
    false
}

/// Creates a directory only this user may enter (0700 on Unix).
pub fn create_private_dir(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Narrows an existing file to this user (0600 on Unix).
pub fn restrict(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn private_files_are_owner_only_and_replace_atomically() {
        let dir = std::env::temp_dir().join(format!("or-fsx-{}", uuid::Uuid::new_v4()));
        create_private_dir(&dir).unwrap();
        let file = dir.join("token");
        write_private(&file, b"one").unwrap();
        write_private(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&dir), 0o700);
        assert!(!dir.join("token.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// A virus scanner, a backup or an indexer opens a file for a moment
    /// right after it was written, and Windows refuses to replace it then.
    #[test]
    fn a_file_another_program_holds_for_a_moment_is_still_replaced() {
        let dir = std::env::temp_dir().join(format!("or-fsx-{}", uuid::Uuid::new_v4()));
        create_private_dir(&dir).unwrap();
        let file = dir.join("state.json");
        write_private(&file, b"one").unwrap();
        const FILE_SHARE_READ: u32 = 1;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&file)
            .unwrap();
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(held);
        });
        write_private(&file, b"two").unwrap();
        scanner.join().unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        fs::remove_dir_all(&dir).unwrap();
    }
}
