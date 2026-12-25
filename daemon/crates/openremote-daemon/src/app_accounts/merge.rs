//! One of the person's settings files in an added account. The App writes to
//! the account's own one too, so the two are merged entry by entry: what RMA
//! brought follows the person's file, and what the App wrote or changed there
//! stays.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::path::Path;

use openremote_core::fsx::write_private;

use super::setup::digest;
use crate::plugin_runtime::scope::is_link;

/// A settings file, or a value in one.
trait Tree: Clone + PartialEq + Display {
    fn empty() -> Self;
    /// What a table has in it, and `None` for any other value.
    fn children(&self) -> Option<Vec<(&String, &Self)>>;
    fn get(&self, name: &str) -> Option<&Self>;
    /// `None` when there is no table under `name`.
    fn table(&mut self, name: &str) -> Option<&mut Self>;
    fn set(&mut self, name: &str, value: Self);
    fn unset(&mut self, name: &str);
}

macro_rules! tree {
    ($value:ty, $table:path, $map:ty, $as_table:ident, $as_table_mut:ident) => {
        impl Tree for $value {
            fn empty() -> Self {
                $table(<$map>::new())
            }
            fn children(&self) -> Option<Vec<(&String, &Self)>> {
                Some(self.$as_table()?.iter().collect())
            }
            fn get(&self, name: &str) -> Option<&Self> {
                self.$as_table()?.get(name)
            }
            fn table(&mut self, name: &str) -> Option<&mut Self> {
                let value = self.$as_table_mut()?.get_mut(name)?;
                value.$as_table().is_some().then_some(value)
            }
            fn set(&mut self, name: &str, value: Self) {
                if let Some(table) = self.$as_table_mut() {
                    table.insert(name.to_owned(), value);
                }
            }
            fn unset(&mut self, name: &str) {
                if let Some(table) = self.$as_table_mut() {
                    table.remove(name);
                }
            }
        }
    };
}

tree!(
    toml::Value,
    toml::Value::Table,
    toml::Table,
    as_table,
    as_table_mut
);
tree!(
    serde_json::Value,
    serde_json::Value::Object,
    serde_json::Map<String, serde_json::Value>,
    as_object,
    as_object_mut
);

/// A top-level value, or one entry of a top-level table.
type Place = (String, Option<String>);
/// What each entry RMA brought looked like, by its place in the file.
type Brought = BTreeMap<String, String>;

/// Brings the TOML file `name` of the folder `own` into the account's home.
/// `clean` takes out what must not come along.
pub(super) fn bring_toml(
    own: &Path,
    home: &Path,
    name: &str,
    clean: impl FnOnce(&mut toml::Table),
) -> Result<(), String> {
    bring(
        own,
        home,
        name,
        |text| text.parse().ok().map(toml::Value::Table),
        |file| {
            if let toml::Value::Table(table) = file {
                clean(table);
            }
        },
        |file| toml::to_string(file).ok(),
    )
}

/// The same for a JSON file, which has an object in it.
pub(super) fn bring_json(
    own: &Path,
    home: &Path,
    name: &str,
    clean: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) -> Result<(), String> {
    bring_json_as(own, home, name, |file| file, clean, |file| file)
}

/// The same for a file with deeper tables that have to be merged entry by
/// entry: `spread` puts them at the top, and `gather` puts them back.
pub(super) fn bring_json_as(
    own: &Path,
    home: &Path,
    name: &str,
    spread: impl Fn(serde_json::Value) -> serde_json::Value,
    clean: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
    gather: impl FnOnce(serde_json::Value) -> serde_json::Value,
) -> Result<(), String> {
    bring(
        own,
        home,
        name,
        |text| {
            if text.trim().is_empty() {
                return Some(Tree::empty());
            }
            serde_json::from_str(text)
                .ok()
                .filter(serde_json::Value::is_object)
                .map(&spread)
        },
        |file| {
            if let Some(object) = file.as_object_mut() {
                clean(object);
            }
        },
        |file| serde_json::to_string_pretty(&gather(file.clone())).ok(),
    )
}

/// Where it is noted what was brought into the file `name`, next to it.
pub(super) fn notes(name: &str) -> String {
    let stem = name.split('.').next().unwrap_or(name);
    format!(".rma-{stem}.json")
}

fn bring<T: Tree>(
    own: &Path,
    home: &Path,
    name: &str,
    parse: impl Fn(&str) -> Option<T>,
    clean: impl FnOnce(&mut T),
    write: impl FnOnce(&T) -> Option<String>,
) -> Result<(), String> {
    let failed = |_| format!("Couldn't bring your {name} into the account.");
    let notes = home.join(notes(name));
    let to = home.join(name);
    if is_link(&to) {
        return Ok(());
    }
    let read = |path: &Path| match std::fs::read_to_string(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
        text => Ok(text.ok()),
    };
    let here = read(&to)?;
    // Without the account's file, nothing in it was brought.
    let mut brought: Brought = here
        .as_ref()
        .and_then(|_| std::fs::read(&notes).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    let parsed = |text: Option<String>| match text {
        None => Ok(T::empty()),
        Some(text) => {
            parse(&text).ok_or_else(|| format!("Couldn't read {name}, so it isn't in the account."))
        }
    };
    let mut theirs = parsed(read(&own.join(name))?)?;
    clean(&mut theirs);
    let before = parsed(here)?;
    let mut after = before.clone();
    let known = brought.clone();
    merge(&theirs, &mut after, &mut brought);
    if after != before {
        let text = write(&after).ok_or_else(|| format!("Couldn't write {name}."))?;
        write_private(&to, text.as_bytes()).map_err(failed)?;
    }
    if brought != known {
        let bytes = serde_json::to_vec(&brought).map_err(|error| error.to_string())?;
        write_private(&notes, &bytes).map_err(failed)?;
    }
    Ok(())
}

fn entries<T: Tree>(file: &T) -> BTreeMap<Place, &T> {
    let mut entries = BTreeMap::new();
    for (name, value) in file.children().unwrap_or_default() {
        match value.children() {
            Some(children) => entries.extend(
                children
                    .into_iter()
                    .map(|(key, value)| ((name.clone(), Some(key.clone())), value)),
            ),
            None => {
                entries.insert((name.clone(), None), value);
            }
        }
    }
    entries
}

fn key((name, entry): &Place) -> String {
    serde_json::json!([name, entry]).to_string()
}

fn mark(value: &impl Tree) -> String {
    digest(value.to_string().as_bytes())
}

fn merge<T: Tree>(theirs: &T, here: &mut T, brought: &mut Brought) {
    let theirs = entries(theirs);
    let there = entries(here)
        .into_iter()
        .map(|(place, value)| (place, mark(value)))
        .collect::<BTreeMap<_, _>>();
    for (place, value) in &theirs {
        let key = key(place);
        let follow = match (there.get(place), brought.get(&key)) {
            // The App took it out, or has one of its own.
            (None, Some(_)) | (Some(_), None) => false,
            (None, None) => true,
            (Some(now), Some(before)) => now == before,
        };
        if follow && put(here, place, (*value).clone()) {
            brought.insert(key, mark(*value));
        }
    }
    let kept = theirs.keys().map(key).collect::<Vec<_>>();
    for (place, now) in &there {
        let key = key(place);
        if !kept.contains(&key) && brought.get(&key) == Some(now) {
            take(here, place);
        }
    }
    brought.retain(|key, _| kept.contains(key));
}

/// Whether it fits: a value never takes the place of a table, or a table of
/// a value.
fn put<T: Tree>(here: &mut T, (name, entry): &Place, value: T) -> bool {
    let Some(entry) = entry else {
        if here.get(name).is_some_and(|now| now.children().is_some()) {
            return false;
        }
        here.set(name, value);
        return true;
    };
    if here.get(name).is_none() {
        here.set(name, T::empty());
    }
    let Some(table) = here.table(name) else {
        return false;
    };
    table.set(entry, value);
    true
}

fn take<T: Tree>(here: &mut T, (name, entry): &Place) {
    let Some(entry) = entry else {
        here.unset(name);
        return;
    };
    let Some(table) = here.table(name) else {
        return;
    };
    table.unset(entry);
    if table.children().is_some_and(|left| left.is_empty()) {
        here.unset(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_settings_are_merged_like_toml_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (own, home) = (dir.path().join("own"), dir.path().join("home"));
        for folder in [&own, &home] {
            std::fs::create_dir(folder).unwrap();
        }
        let write = |folder: &Path, text: &str| {
            std::fs::write(folder.join("settings.json"), text).unwrap();
        };
        let brought = || {
            bring_json(&own, &home, "settings.json", |settings| {
                settings.remove("secret");
            })
            .unwrap();
            let text = std::fs::read_to_string(home.join("settings.json")).unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()
        };
        write(
            &own,
            r#"{"theme": "dark", "secret": "x", "ui": {"a": 1}, "list": [1]}"#,
        );
        let wanted = serde_json::json!({"theme": "dark", "ui": {"a": 1}, "list": [1]});
        assert_eq!(brought(), wanted);

        // The App adds one entry and changes another.
        write(
            &home,
            r#"{"theme": "light", "ui": {"a": 1, "own": 2}, "list": [1], "seen": "1.0"}"#,
        );
        write(&own, r#"{"theme": "blue", "ui": {"a": 3}}"#);
        for _ in 0..2 {
            let wanted =
                serde_json::json!({"theme": "light", "ui": {"a": 3, "own": 2}, "seen": "1.0"});
            assert_eq!(brought(), wanted);
        }

        write(&own, "[]");
        assert!(bring_json(&own, &home, "settings.json", |_| {}).is_err());
    }
}
