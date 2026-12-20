use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Binding {
    pub keys: Option<String>,
    #[serde(default)]
    pub enabled: bool,
}

pub(super) type Bindings = BTreeMap<String, Binding>;

pub(super) fn parse(keys: &str) -> Result<Shortcut, &'static str> {
    if keys.len() > 80 {
        return Err("The shortcut is too long");
    }
    let explicit = keys
        .split('+')
        .map(|part| {
            let part = part.trim();
            if part.eq_ignore_ascii_case("win") {
                "Super"
            } else {
                part
            }
        })
        .collect::<Vec<_>>();
    if explicit.iter().any(|part| {
        part.to_ascii_lowercase().contains("orctrl")
            || part.to_ascii_lowercase().contains("orcontrol")
    }) {
        return Err("Use explicit shortcut modifiers");
    }
    let hotkey: Shortcut = explicit.join("+").parse().map_err(|_| "Invalid shortcut")?;
    if !hotkey
        .mods
        .intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER)
    {
        return Err("Add Control, Alt or the system modifier to a global shortcut");
    }
    Ok(hotkey)
}

fn reserved(key: Shortcut) -> bool {
    let has = |mods| key.mods.contains(mods);
    if cfg!(windows) {
        // Windows reserves the Windows-logo chord space and F12 (debugger).
        has(Modifiers::SUPER)
            || key.key == Code::F12
            || (key.key == Code::Tab && has(Modifiers::ALT))
            || (key.key == Code::Delete && has(Modifiers::CONTROL | Modifiers::ALT))
    } else {
        cfg!(target_os = "macos") && key.key == Code::Tab && has(Modifiers::SUPER)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Status {
    Unbound,
    Disabled,
    Suspended,
    Invalid,
    Reserved,
    InApp,
    Duplicate,
    Active,
    OsRefused,
}

#[derive(Clone, Serialize)]
pub(super) struct Row {
    id: String,
    keys: Option<String>,
    enabled: bool,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub(super) trait Backend {
    fn register(&mut self, key: Shortcut) -> Result<(), String>;
    fn unregister(&mut self, key: Shortcut) -> Result<(), String>;
}

#[derive(Default)]
pub(super) struct Registry {
    // A retained error means the OS did not confirm release.
    held: HashMap<Shortcut, Option<String>>,
    dispatch: HashMap<Shortcut, String>,
    pub rows: Vec<Row>,
    pub release_errors: Vec<String>,
}

impl Registry {
    pub fn action(&self, key: Shortcut) -> Option<&str> {
        self.dispatch.get(&key).map(String::as_str)
    }

    pub fn apply(
        &mut self,
        backend: &mut impl Backend,
        saved: &Bindings,
        handlers: &[String],
        in_app: &HashSet<Shortcut>,
        suspended: bool,
    ) {
        let mut claims = HashSet::new();
        let mut wanted = Vec::new();
        self.rows = handlers
            .iter()
            .map(|id| {
                let binding = saved.get(id);
                let keys = binding.and_then(|binding| binding.keys.as_deref());
                let enabled = binding.is_some_and(|binding| binding.enabled);
                let mut row = Row {
                    id: id.clone(),
                    keys: keys.map(str::to_owned),
                    enabled,
                    status: Status::Unbound,
                    detail: None,
                };
                row.status = match (keys, enabled, suspended) {
                    (None, _, _) => Status::Unbound,
                    (_, false, _) => Status::Disabled,
                    (_, _, true) => Status::Suspended,
                    (Some(keys), true, false) => match parse(keys) {
                        Err(reason) => {
                            row.detail = Some(reason.into());
                            Status::Invalid
                        }
                        Ok(key) if reserved(key) => Status::Reserved,
                        Ok(key) if in_app.contains(&key) => Status::InApp,
                        Ok(key) if !claims.insert(key) => Status::Duplicate,
                        Ok(key) => {
                            wanted.push(key);
                            Status::Active
                        }
                    },
                };
                row
            })
            .collect();

        // Stop dispatch before releasing. If removal fails, keep ownership so
        // the app can retry, but never dispatch a disabled or changed binding.
        self.dispatch.clear();
        self.release_errors.clear();
        self.held.retain(|key, release_error| {
            if release_error.is_none() && claims.contains(key) {
                return true;
            }
            match backend.unregister(*key) {
                Ok(()) => false,
                Err(error) => {
                    self.release_errors.push(error.clone());
                    *release_error = Some(error);
                    true
                }
            }
        });
        for (row, key) in self
            .rows
            .iter_mut()
            .filter(|row| row.status == Status::Active)
            .zip(wanted)
        {
            let result = match self.held.get(&key) {
                Some(Some(reason)) => Err(reason.clone()),
                Some(None) => Ok(()),
                None => backend.register(key),
            };
            if let Err(reason) = result {
                row.status = Status::OsRefused;
                row.detail = Some(reason);
                continue;
            }
            self.held.insert(key, None);
            self.dispatch.insert(key, row.id.clone());
        }
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
