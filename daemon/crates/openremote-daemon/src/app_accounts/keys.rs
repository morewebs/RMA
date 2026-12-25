//! One key per account, for Apps that take a key instead of a login. Sealed
//! for this user on Windows, in a file only the owner can read elsewhere.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use openremote_core::fsx::{create_private_dir, write_private};
use openremote_core::{EndpointSecret, protected};
use openremote_harness::AccountLaunch;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{read_login_file, setup};

const ERROR: &str = "Couldn't access this account's saved key.";
const MAX_CHARS: usize = 8 * 1024;
const DIR: &str = "keys";

/// A key, and the one other value some Apps ask for with it.
#[derive(Clone)]
pub(crate) struct AccountKey {
    pub key: EndpointSecret,
    pub extra: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extra: Option<String>,
}

impl AccountKey {
    /// What the person typed, or why it cannot be used. Never repeats it.
    pub fn typed(key: &str, extra: Option<&str>) -> Result<Self, String> {
        let extra = extra.map(str::trim).filter(|extra| !extra.is_empty());
        let key = key.trim();
        if key.is_empty() {
            return Err("Enter a key.".into());
        }
        let usable = |text: &str| text.len() <= MAX_CHARS && !text.chars().any(char::is_control);
        if !usable(key) || key.contains(char::is_whitespace) || !extra.is_none_or(usable) {
            return Err("That doesn't look like a key. Check it and try again.".into());
        }
        Ok(Self {
            key: EndpointSecret::new(key.into()),
            extra: extra.map(str::to_owned),
        })
    }
}

/// Whether an App started one way runs on the same key as one started the
/// other way. The other value an App asks for travels in its variables.
pub(crate) fn same(one: &AccountLaunch, other: &AccountLaunch) -> bool {
    let key = |launch: &AccountLaunch| {
        let (_, key) = launch.secret.as_ref()?;
        Some(key.expose_secret().to_owned())
    };
    key(one) == key(other) && one.env == other.env
}

fn file(id: Uuid) -> String {
    format!("{DIR}/{id}.key")
}

pub(super) fn save(root: &Path, id: Uuid, key: &AccountKey) -> Result<(), String> {
    let saved = Saved {
        key: key.key.expose_secret().into(),
        extra: key.extra.clone(),
    };
    let bytes = serde_json::to_vec(&saved).map_err(|_| ERROR)?;
    let sealed = protected::seal(&bytes).map_err(|_| ERROR)?;
    create_private_dir(root).map_err(|_| ERROR)?;
    let path = path(root, id)?;
    create_private_dir(&root.join(DIR)).map_err(|_| ERROR)?;
    // A name of its own avoids following a stale or planted scratch file.
    let scratch = root.join(DIR).join(format!("{}.stage", Uuid::new_v4()));
    let written = write_private(&scratch, &sealed).and_then(|()| fs::rename(&scratch, path));
    if written.is_err() {
        let _ = fs::remove_file(&scratch);
    }
    written.map_err(|_| ERROR.into())
}

pub(super) fn read(root: &Path, id: Uuid) -> Result<AccountKey, String> {
    let sealed = read_login_file(root, &file(id)).ok_or(ERROR)?;
    let bytes = protected::open(&sealed).map_err(|_| ERROR)?;
    let saved: Saved = serde_json::from_slice(&bytes).map_err(|_| ERROR)?;
    Ok(AccountKey {
        key: EndpointSecret::new(saved.key),
        extra: saved.extra,
    })
}

pub(super) fn erase(root: &Path, id: Uuid) -> Result<(), String> {
    match fs::remove_file(path(root, id)?) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(ERROR.into()),
        _ => Ok(()),
    }
}

fn path(root: &Path, id: Uuid) -> Result<PathBuf, String> {
    setup::inside(root, &file(id)).ok_or_else(|| ERROR.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_saved_read_and_erased_without_showing_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let id = Uuid::new_v4();
        assert!(read(&root, id).is_err());
        let typed = AccountKey::typed(" made-up-key\n", Some(" team ")).unwrap();
        save(&root, id, &typed).unwrap();
        #[cfg(windows)]
        assert!(
            !fs::read(root.join(file(id)))
                .unwrap()
                .windows(b"made-up-key".len())
                .any(|bytes| bytes == b"made-up-key")
        );
        let key = read(&root, id).unwrap();
        assert_eq!(key.key.expose_secret(), "made-up-key");
        assert_eq!(key.extra.as_deref(), Some("team"));
        assert!(read(&root, Uuid::new_v4()).is_err());
        erase(&root, id).unwrap();
        erase(&root, id).unwrap();
        assert!(read(&root, id).is_err());
    }

    #[test]
    fn a_refused_key_is_not_repeated() {
        for wrong in ["", "  ", "two words", "line\nbreak", &"x".repeat(9000)] {
            let Err(error) = AccountKey::typed(wrong, None) else {
                panic!("a wrong key was taken");
            };
            assert!(wrong.trim().is_empty() || !error.contains(wrong));
        }
        assert!(AccountKey::typed("fine", Some("bad\u{7}team")).is_err());
        assert!(
            AccountKey::typed("fine", Some(" "))
                .unwrap()
                .extra
                .is_none()
        );
    }
}
