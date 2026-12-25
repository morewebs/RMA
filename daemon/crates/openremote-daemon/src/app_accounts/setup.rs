//! Brings the person's own setup into an account's home: folders as links,
//! files as copies. The App may write in its home, and what it wrote stays.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use openremote_core::fsx::{create_private_dir, write_private};
use sha2::{Digest as _, Sha256};

use super::merge;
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

/// Takes the setup out of a deleted account's home: `names`, and what was
/// copied. It can have keys in it, such as those of an MCP server, so a file
/// goes whole, with what the App changed there. A folder stays when the App
/// has something of its own in it.
pub(super) fn forget(home: &Path, names: &[&str]) -> Result<(), String> {
    let failed = |_| "The account's copy of your setup could not be cleared.".to_string();
    let copied = copies(home);
    let places = copied
        .keys()
        .map(String::as_str)
        .chain(names.iter().copied())
        .filter_map(|name| inside(home, name))
        .collect::<Vec<_>>();
    for place in &places {
        take_out(place).map_err(failed)?;
    }
    // Last, so that the next try still knows what was copied.
    let of_home = std::iter::once(home.join(COPIED));
    let notes = places.iter().flat_map(|place| {
        let name = place.file_name().and_then(|name| name.to_str());
        let notes = [Some(COPIED.to_owned()), name.map(merge::notes)];
        notes
            .into_iter()
            .flatten()
            .map(move |note| place.with_file_name(note))
    });
    for note in notes.chain(of_home) {
        match fs::remove_file(note) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(failed(error)),
            _ => {}
        }
    }
    Ok(())
}

/// Only links go, never what they lead to.
fn take_out(place: &Path) -> std::io::Result<()> {
    if is_link(place) {
        return unlink(place);
    }
    let Ok(there) = place.symlink_metadata() else {
        return Ok(());
    };
    if !there.is_dir() {
        return fs::remove_file(place);
    }
    let name = place.file_name().and_then(|name| name.to_str());
    if name.is_some_and(|name| name.starts_with(".rma-")) {
        return fs::remove_dir_all(place);
    }
    for child in fs::read_dir(place)?.flatten() {
        if is_link(&child.path()) {
            unlink(&child.path())?;
        }
    }
    let _ = fs::remove_dir(place);
    Ok(())
}

/// For the tests of the Apps: nothing but `left` and its chats is in the
/// home of a deleted account.
#[cfg(test)]
pub(super) fn assert_forgotten(home: &Path, app: &dyn super::apps::AccountApp, left: &[&str]) {
    fs::create_dir_all(home.join("chats")).unwrap();
    fs::write(home.join("chats/one.jsonl"), "a chat").unwrap();
    for _ in 0..2 {
        forget(home, app.brought()).unwrap();
    }
    let mut found = BTreeSet::new();
    let mut folders = vec![home.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() && !is_link(&path) {
                folders.push(path);
            } else {
                let path = path.strip_prefix(home).unwrap().to_str().unwrap();
                found.insert(path.replace('\\', "/"));
            }
        }
    }
    let wanted = left.iter().copied().chain(["chats/one.jsonl"]);
    assert_eq!(found, wanted.map(str::to_owned).collect::<BTreeSet<_>>());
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
    fn a_deleted_account_forgets_the_setup_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        fs::create_dir(&home).unwrap();
        for folder in ["linked", "skills/one", "agents/two"] {
            fs::create_dir_all(own.join(folder)).unwrap();
            fs::write(own.join(folder).join("text"), "theirs").unwrap();
        }
        fs::write(own.join("skills/note"), "theirs").unwrap();
        fs::write(own.join("mcp.json"), "a made-up key").unwrap();
        link_dir(&own.join("linked"), &home, "linked").unwrap();
        for name in ["skills", "agents"] {
            share_dir(&own.join(name), &home, name).unwrap();
        }
        copy_file(&own.join("mcp.json"), &home, "nested/mcp.json").unwrap();
        // The App wrote in all of them.
        fs::write(home.join("nested/mcp.json"), "a made-up key, and more").unwrap();
        fs::write(home.join("skills/own"), "app").unwrap();
        fs::write(home.join("chat.jsonl"), "a chat").unwrap();

        for _ in 0..2 {
            forget(&home, &["linked", "skills", "agents", "never-there"]).unwrap();
            for gone in [
                "linked",
                "agents",
                "skills/one",
                "skills/note",
                "nested/mcp.json",
                COPIED,
            ] {
                assert!(home.join(gone).symlink_metadata().is_err(), "{gone}");
            }
            assert_eq!(read(&home.join("skills/own")), "app");
            assert_eq!(read(&home.join("chat.jsonl")), "a chat");
        }
        for name in ["linked", "skills/one", "agents/two"] {
            assert_eq!(read(&own.join(name).join("text")), "theirs");
        }
        // A folder on the way there that is a link by now is not followed.
        copy_file(&own.join("mcp.json"), &home, "away/mcp.json").unwrap();
        fs::remove_dir_all(home.join("away")).unwrap();
        link_dir(&own, &home, "away").unwrap();
        forget(&home, &["away/skills"]).unwrap();
        assert_eq!(read(&own.join("mcp.json")), "a made-up key");
        assert!(own.join("skills/note").exists());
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
