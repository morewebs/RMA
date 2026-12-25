//! Brings the person's own setup into an account's home: folders as links,
//! files as copies. The App may write in its home, and what it wrote stays.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use openremote_core::fsx::{create_private_dir, write_private};
use sha2::{Digest as _, Sha256};

use crate::plugin_runtime::scope::is_link;

/// What the files copied into a home looked like when they were copied.
const COPIED: &str = ".rma-setup.json";
/// Setup files are small. A larger one in a shared folder is something else.
const MAX_SHARED_BYTES: u64 = 1024 * 1024;

/// `name` under `home`, when no folder on the way there is a link. `name` is
/// relative, with forward slashes.
pub(super) fn inside(home: &Path, name: &str) -> Option<PathBuf> {
    let mut path = home.to_path_buf();
    let mut parts = Path::new(name).components().peekable();
    parts.peek()?;
    while let Some(part) = parts.next() {
        let Component::Normal(part) = part else {
            return None;
        };
        path.push(part);
        if parts.peek().is_some() && is_link(&path) {
            return None;
        }
    }
    Some(path)
}

/// `inside`, with the folders on the way there made.
fn place(home: &Path, name: &str) -> Result<PathBuf, String> {
    let path =
        inside(home, name).ok_or_else(|| format!("{name} would be outside the account's home."))?;
    if let Some(parent) = path.parent() {
        create_private_dir(parent).map_err(|error| failed(name, &error))?;
    }
    Ok(path)
}

fn failed(name: &str, error: &std::io::Error) -> String {
    format!("Couldn't bring your {name} into the account: {error}")
}

/// Makes `name` in the account's home a link to the folder `from`: a junction
/// on Windows, a symlink elsewhere. A folder the App made there itself stays,
/// and a `from` that is not there is skipped.
pub(crate) fn link_dir(from: &Path, home: &Path, name: &str) -> Result<(), String> {
    let to = place(home, name)?;
    if is_link(&to) {
        let same = |a: &Path, b: &Path| Some(a.canonicalize().ok()? == b.canonicalize().ok()?);
        if same(&to, from) == Some(true) {
            return Ok(());
        }
        unlink(&to).map_err(|error| failed(name, &error))?;
    } else if to.symlink_metadata().is_ok() {
        return Ok(());
    }
    if !from.is_dir() {
        return Ok(());
    }
    let from = std::path::absolute(from).map_err(|error| failed(name, &error))?;
    make_link(&from, &to).map_err(|error| failed(name, &error))
}

/// Only the link goes, never what it leads to.
fn unlink(link: &Path) -> std::io::Result<()> {
    if cfg!(windows) {
        fs::remove_dir(link).or_else(|_| fs::remove_file(link))
    } else {
        fs::remove_file(link)
    }
}

/// Brings what is in the folder `from` into the folder `name` of the
/// account's home, for an App that keeps things of its own there: folders as
/// links, files as copies. Hidden ones are the App's. What is gone from
/// `from` goes from the account too.
pub(crate) fn share_dir(from: &Path, home: &Path, name: &str) -> Result<(), String> {
    let to = home.join(name);
    if is_link(&to) || (!from.is_dir() && !to.is_dir()) {
        return Ok(());
    }
    let named = |path: &Path| {
        let name = path.file_name()?.to_str()?;
        (!name.starts_with('.')).then(|| name.to_owned())
    };
    // What the account has first, so that what is gone is noticed.
    let there = fs::read_dir(&to).into_iter().flatten().flatten();
    let mut names = there
        .filter(|entry| is_link(&entry.path()) && !entry.path().exists())
        .filter_map(|entry| named(&entry.path()))
        .collect::<BTreeSet<_>>();
    let copied = copies(home);
    names.extend(
        copied
            .keys()
            .filter_map(|copy| copy.strip_prefix(name)?.strip_prefix('/'))
            .map(str::to_owned),
    );
    let theirs = fs::read_dir(from).into_iter().flatten().flatten();
    names.extend(theirs.filter_map(|entry| named(&entry.path())));
    for child in names {
        let source = from.join(&child);
        let child = format!("{name}/{child}");
        let size = fs::metadata(&source).map(|meta| (meta.is_file(), meta.len()));
        match size {
            Ok((true, size)) if size > MAX_SHARED_BYTES => {}
            Ok((true, _)) => copy_file(&source, home, &child)?,
            Ok((false, _)) => link_dir(&source, home, &child)?,
            Err(_) if copied.contains_key(&child) => copy_file(&source, home, &child)?,
            Err(_) => link_dir(&source, home, &child)?,
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn make_link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

/// A junction needs no privilege, which a symlink does.
#[cfg(windows)]
fn make_link(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    // The paths travel as variables: cmd reads neither `&` nor `%` in them.
    let made = std::process::Command::new("cmd")
        .raw_arg(r#"/D /V:OFF /C mklink /J "%RMA_LINK_AT%" "%RMA_LINK_TO%""#)
        .env("RMA_LINK_AT", to)
        .env("RMA_LINK_TO", from)
        .stdin(std::process::Stdio::null())
        .creation_flags(openremote_harness::creation_flags())
        .output()?;
    if made.status.success() && is_link(to) {
        return Ok(());
    }
    Err(std::io::Error::other("Windows could not make the link"))
}

fn copies(home: &Path) -> BTreeMap<String, String> {
    fs::read(home.join(COPIED))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

fn save_copies(home: &Path, name: &str, copied: &BTreeMap<String, String>) -> Result<(), String> {
    let copied = serde_json::to_vec(copied).map_err(|error| error.to_string())?;
    write_private(&home.join(COPIED), &copied).map_err(|error| failed(name, &error))
}

/// Copies the file `from` to `name` in the account's home, and again whenever
/// it changes. A file the App wrote or changed there stays. Without a `from`
/// there is no copy.
pub(crate) fn copy_file(from: &Path, home: &Path, name: &str) -> Result<(), String> {
    let mut copied = copies(home);
    let bytes = match fs::read(from) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let Some(before) = copied.remove(name) else {
                return Ok(());
            };
            let to = place(home, name)?;
            if !is_link(&to) && fs::read(&to).is_ok_and(|now| digest(&now) == before) {
                fs::remove_file(&to).map_err(|error| failed(name, &error))?;
            }
            return save_copies(home, name, &copied);
        }
        Err(error) => return Err(failed(name, &error)),
    };
    let to = place(home, name)?;
    let wanted = digest(&bytes);
    if let Ok(there) = to.symlink_metadata() {
        if !there.is_file() {
            return Ok(());
        }
        let now = digest(&fs::read(&to).map_err(|error| failed(name, &error))?);
        if now == wanted || copied.get(name) != Some(&now) {
            return Ok(());
        }
    }
    write_private(&to, &bytes).map_err(|error| failed(name, &error))?;
    copied.insert(name.into(), wanted);
    save_copies(home, name, &copied)
}

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_linked_folder_follows_the_original_and_never_replaces_a_real_one() {
        let dir = tempfile::tempdir().unwrap();
        let (home, skills) = (dir.path().join("home & more"), dir.path().join("skills"));
        fs::create_dir(&home).unwrap();
        link_dir(&skills, &home, "skills").unwrap();
        assert!(!home.join("skills").exists(), "a missing folder is skipped");

        fs::create_dir(&skills).unwrap();
        fs::write(skills.join("one"), "1").unwrap();
        for _ in 0..2 {
            link_dir(&skills, &home, "skills").unwrap();
            assert_eq!(read(&home.join("skills").join("one")), "1");
        }
        // Another original: the link moves, and the old folder is untouched.
        let other = dir.path().join("other");
        fs::create_dir(&other).unwrap();
        link_dir(&other, &home, "skills").unwrap();
        assert!(!home.join("skills").join("one").exists());
        assert_eq!(read(&skills.join("one")), "1");

        fs::create_dir(home.join("rules")).unwrap();
        fs::write(home.join("rules").join("own"), "app").unwrap();
        link_dir(&skills, &home, "rules").unwrap();
        assert_eq!(read(&home.join("rules").join("own")), "app");
    }

    #[test]
    fn a_copied_file_is_refreshed_until_the_app_changes_it() {
        let dir = tempfile::tempdir().unwrap();
        let (home, from) = (dir.path().join("home"), dir.path().join("config"));
        fs::create_dir(&home).unwrap();
        copy_file(&from, &home, "config").unwrap();
        assert!(!home.join("config").exists(), "a missing file is skipped");
        for text in ["one", "two"] {
            fs::write(&from, text).unwrap();
            copy_file(&from, &home, "config").unwrap();
            assert_eq!(read(&home.join("config")), text);
        }
        fs::write(home.join("config"), "the App's").unwrap();
        fs::write(&from, "three").unwrap();
        copy_file(&from, &home, "config").unwrap();
        assert_eq!(read(&home.join("config")), "the App's");
        // One RMA never copied is the App's from the start.
        fs::write(home.join("trust"), "the App's").unwrap();
        copy_file(&from, &home, "trust").unwrap();
        assert_eq!(read(&home.join("trust")), "the App's");
    }

    #[test]
    fn a_shared_folder_keeps_what_the_app_has_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let (home, skills) = (dir.path().join("home"), dir.path().join("skills"));
        fs::create_dir(&home).unwrap();
        share_dir(&skills, &home, "skills").unwrap();
        assert!(!home.join("skills").exists());

        for name in ["one", "own", ".system"] {
            fs::create_dir_all(skills.join(name)).unwrap();
            fs::write(skills.join(name).join("text"), "theirs").unwrap();
        }
        fs::write(skills.join("note"), "theirs").unwrap();
        fs::write(skills.join("changed"), "theirs").unwrap();
        fs::create_dir_all(home.join("skills").join("own")).unwrap();
        fs::write(home.join("skills").join("own").join("text"), "app").unwrap();
        for _ in 0..2 {
            share_dir(&skills, &home, "skills").unwrap();
            let read = |name: &str| read(&home.join("skills").join(name).join("text"));
            assert_eq!((read("one"), read("own")), ("theirs".into(), "app".into()));
            assert!(!home.join("skills").join(".system").exists());
        }
        assert_eq!(read(&home.join("skills").join("note")), "theirs");

        fs::write(home.join("skills").join("changed"), "app").unwrap();
        fs::remove_dir_all(skills.join("one")).unwrap();
        fs::remove_file(skills.join("note")).unwrap();
        fs::remove_file(skills.join("changed")).unwrap();
        share_dir(&skills, &home, "skills").unwrap();
        assert!(!is_link(&home.join("skills").join("one")));
        assert!(!home.join("skills").join("note").exists());
        assert_eq!(read(&home.join("skills").join("changed")), "app");
        assert!(home.join("skills").join("own").exists());
    }

    #[test]
    fn nothing_is_written_through_a_link_out_of_the_home() {
        let dir = tempfile::tempdir().unwrap();
        let (home, outside) = (dir.path().join("home"), dir.path().join("outside"));
        fs::create_dir(&home).unwrap();
        fs::create_dir(&outside).unwrap();
        let from = dir.path().join("config");
        fs::write(&from, "x").unwrap();
        link_dir(&outside, &home, "linked").unwrap();
        assert!(copy_file(&from, &home, "linked/config").is_err());
        assert!(link_dir(&home, &home, "linked/loop").is_err());
        assert!(inside(&home, "linked/config").is_none());
        for name in ["../config", "", "/config"] {
            assert!(copy_file(&from, &home, name).is_err(), "{name}");
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        copy_file(&from, &home, "nested/config").unwrap();
        assert_eq!(read(&home.join("nested").join("config")), "x");
    }
}
