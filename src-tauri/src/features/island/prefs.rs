//! `island.json`, beside `tray.json`: the shell needs to know whether there is
//! an island before any webview has loaded.

use std::path::Path;

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    pub enabled: bool,
    pub open_on_hover: bool,
    pub hide_when_folded: bool,
    pub fold_away_minutes: i64,
    pub auto_fold_seconds: i64,
}

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Patch {
    pub enabled: Option<bool>,
    pub open_on_hover: Option<bool>,
    pub hide_when_folded: Option<bool>,
    pub fold_away_minutes: Option<i64>,
    pub auto_fold_seconds: Option<i64>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: false,
            open_on_hover: false,
            hide_when_folded: false,
            fold_away_minutes: 3,
            auto_fold_seconds: 15,
        }
    }
}

impl Prefs {
    pub(crate) fn merged(&self, patch: Patch) -> Self {
        Self {
            enabled: patch.enabled.unwrap_or(self.enabled),
            open_on_hover: patch.open_on_hover.unwrap_or(self.open_on_hover),
            hide_when_folded: patch.hide_when_folded.unwrap_or(self.hide_when_folded),
            fold_away_minutes: patch.fold_away_minutes.unwrap_or(self.fold_away_minutes),
            auto_fold_seconds: patch.auto_fold_seconds.unwrap_or(self.auto_fold_seconds),
        }
        .normalized()
    }

    fn normalized(mut self) -> Self {
        self.fold_away_minutes = self.fold_away_minutes.clamp(1, 1440);
        self.auto_fold_seconds = self.auto_fold_seconds.clamp(5, 120);
        self
    }

    /// Field by field, so one damaged value never resets the rest.
    fn read(value: &Value) -> Self {
        let kept = Self::default();
        kept.merged(Patch {
            enabled: value["enabled"].as_bool(),
            open_on_hover: value["openOnHover"].as_bool(),
            hide_when_folded: value["hideWhenFolded"].as_bool(),
            fold_away_minutes: value["foldAwayMinutes"].as_i64(),
            auto_fold_seconds: value["autoFoldSeconds"].as_i64(),
        })
    }

    pub(crate) fn load(path: Option<&Path>) -> Self {
        path.and_then(|path| std::fs::read(path).ok())
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .map_or_else(Self::default, |value| Self::read(&value))
    }

    /// Written aside and renamed over, so a crash leaves the old file whole.
    pub(crate) fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let aside = path.with_extension("json.tmp");
        std::fs::write(&aside, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&aside, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_unknown_and_damaged_fields_read_as_the_default() {
        let read = Prefs::read(&serde_json::json!({
            "enabled": true, "openOnHover": "yes", "later": 4,
            "autoFoldSeconds": 500, "foldAwayMinutes": 0
        }));
        assert_eq!(
            read,
            Prefs {
                enabled: true,
                fold_away_minutes: 1,
                auto_fold_seconds: 120,
                ..Prefs::default()
            }
        );
        assert_eq!(Prefs::read(&serde_json::json!([1])), Prefs::default());
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let dir = std::env::temp_dir().join(format!("rma-island-prefs-{}", std::process::id()));
        let path = dir.join("island.json");
        assert_eq!(Prefs::load(Some(&path)), Prefs::default());
        let prefs = Prefs::default().merged(Patch {
            enabled: Some(true),
            hide_when_folded: Some(true),
            auto_fold_seconds: Some(30),
            ..Patch::default()
        });
        prefs.save(&path).unwrap();
        prefs.save(&path).unwrap();
        assert_eq!(Prefs::load(Some(&path)), prefs);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
