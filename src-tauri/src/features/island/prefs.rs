//! `island.json`, beside `tray.json`: the shell needs to know whether there is
//! an island before any webview has loaded.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

const FOLDED_STYLES: [&str; 7] = [
    "companion",
    "time",
    "datetime",
    "usage",
    "playing",
    "empty",
    "nothing",
];
pub(crate) const PRIMARY: &str = "primary";
pub(crate) const CURSOR: &str = "cursor";
const TOP: &str = "top";
pub(crate) const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];
/// Beside the main App, which takes none.
const MAX_SLOTS: usize = 4;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    pub enabled: bool,
    pub open_on_hover: bool,
    pub fold_away_minutes: i64,
    pub auto_fold_seconds: i64,
    pub folded_style: String,
    pub compact_clock: bool,
    pub display: String,
    pub click_opens: bool,
    pub main_app: String,
    pub slots: Vec<String>,
    pub slot_colours: BTreeMap<String, String>,
    /// Apps with a usage pill in the open island.
    pub usage_open: Vec<String>,
    pub usage_compact: bool,
    /// The App the compact gauge and the folded line speak for.
    pub usage_app: String,
    /// What each App has left, in the tray's menu.
    pub usage_tray: bool,
    /// The top centre, or a corner such as `bottom-right`.
    pub position: String,
}

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Patch {
    pub enabled: Option<bool>,
    pub open_on_hover: Option<bool>,
    pub fold_away_minutes: Option<i64>,
    pub auto_fold_seconds: Option<i64>,
    pub folded_style: Option<String>,
    pub compact_clock: Option<bool>,
    pub display: Option<String>,
    pub click_opens: Option<bool>,
    pub main_app: Option<String>,
    pub slots: Option<Vec<String>>,
    pub slot_colours: Option<BTreeMap<String, String>>,
    pub usage_open: Option<Vec<String>>,
    pub usage_compact: Option<bool>,
    pub usage_app: Option<String>,
    pub usage_tray: Option<bool>,
    pub position: Option<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: false,
            open_on_hover: false,
            fold_away_minutes: 3,
            auto_fold_seconds: 15,
            folded_style: "companion".into(),
            compact_clock: false,
            display: PRIMARY.into(),
            click_opens: false,
            main_app: "app:claude".into(),
            slots: Vec::new(),
            slot_colours: BTreeMap::new(),
            usage_open: Vec::new(),
            usage_compact: false,
            usage_app: "claude".into(),
            usage_tray: false,
            position: TOP.into(),
        }
    }
}

impl Prefs {
    pub(crate) fn merged(&self, patch: Patch) -> Self {
        let kept = self.clone();
        Self {
            enabled: patch.enabled.unwrap_or(kept.enabled),
            open_on_hover: patch.open_on_hover.unwrap_or(kept.open_on_hover),
            fold_away_minutes: patch.fold_away_minutes.unwrap_or(kept.fold_away_minutes),
            auto_fold_seconds: patch.auto_fold_seconds.unwrap_or(kept.auto_fold_seconds),
            folded_style: patch.folded_style.unwrap_or(kept.folded_style),
            compact_clock: patch.compact_clock.unwrap_or(kept.compact_clock),
            display: patch.display.unwrap_or(kept.display),
            click_opens: patch.click_opens.unwrap_or(kept.click_opens),
            main_app: patch.main_app.unwrap_or(kept.main_app),
            slots: patch.slots.unwrap_or(kept.slots),
            slot_colours: patch.slot_colours.unwrap_or(kept.slot_colours),
            usage_open: patch.usage_open.unwrap_or(kept.usage_open),
            usage_compact: patch.usage_compact.unwrap_or(kept.usage_compact),
            usage_app: patch.usage_app.unwrap_or(kept.usage_app),
            usage_tray: patch.usage_tray.unwrap_or(kept.usage_tray),
            position: patch.position.unwrap_or(kept.position),
        }
        .normalized()
    }

    pub(crate) fn in_corner(&self) -> bool {
        self.position != TOP
    }

    /// Whether the folded island is only the strip that wakes it.
    pub(crate) fn shows_nothing(&self) -> bool {
        self.folded_style == "nothing"
    }

    fn normalized(mut self) -> Self {
        self.fold_away_minutes = self.fold_away_minutes.clamp(1, 1440);
        self.auto_fold_seconds = self.auto_fold_seconds.clamp(5, 120);
        if !FOLDED_STYLES.contains(&self.folded_style.as_str()) {
            self.folded_style = "companion".into();
        }
        if !CORNERS.contains(&self.position.as_str()) {
            self.position = TOP.into();
        }
        if !(self.display == CURSOR || self.display.starts_with("at:")) {
            self.display = PRIMARY.into();
        }
        self.slots.retain(|id| *id != self.main_app);
        self.slots.truncate(MAX_SLOTS);
        self
    }

    /// Field by field, so one damaged value never resets the rest.
    fn read(value: &Value) -> Self {
        let text = |key: &str| value[key].as_str().map(str::to_owned);
        // An earlier build had a switch where the folded style now is.
        let folded_style = text("foldedStyle").or_else(|| {
            (value["hideWhenFolded"].as_bool() == Some(true)).then(|| "nothing".to_owned())
        });
        Self::default().merged(Patch {
            enabled: value["enabled"].as_bool(),
            open_on_hover: value["openOnHover"].as_bool(),
            fold_away_minutes: value["foldAwayMinutes"].as_i64(),
            auto_fold_seconds: value["autoFoldSeconds"].as_i64(),
            folded_style,
            compact_clock: value["compactClock"].as_bool(),
            display: text("display"),
            click_opens: value["clickOpens"].as_bool(),
            main_app: text("mainApp"),
            slots: list(&value["slots"]),
            slot_colours: value["slotColours"].as_object().map(|map| {
                map.iter()
                    .filter_map(|(id, hex)| Some((id.clone(), hex.as_str()?.to_owned())))
                    .collect()
            }),
            usage_open: list(&value["usageOpen"]),
            usage_compact: value["usageCompact"].as_bool(),
            usage_app: text("usageApp"),
            usage_tray: value["usageTray"].as_bool(),
            position: text("position"),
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

/// The strings of a list, whatever else is in it.
fn list(value: &Value) -> Option<Vec<String>> {
    value.as_array().map(|list| {
        list.iter()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_unknown_and_damaged_fields_read_as_the_default() {
        let read = Prefs::read(&serde_json::json!({
            "enabled": true, "openOnHover": "yes", "later": 4,
            "autoFoldSeconds": 500, "foldAwayMinutes": 0,
            "foldedStyle": "weather", "display": "left", "slots": [1, "app:claude", "bot:a"]
        }));
        assert_eq!(
            read,
            Prefs {
                enabled: true,
                fold_away_minutes: 1,
                auto_fold_seconds: 120,
                slots: vec!["bot:a".into()],
                ..Prefs::default()
            }
        );
        assert_eq!(Prefs::read(&serde_json::json!([1])), Prefs::default());
    }

    #[test]
    fn the_old_hide_switch_reads_as_showing_nothing() {
        let old = serde_json::json!({ "hideWhenFolded": true });
        assert!(Prefs::read(&old).shows_nothing());
        let both = serde_json::json!({ "hideWhenFolded": true, "foldedStyle": "time" });
        assert_eq!(Prefs::read(&both).folded_style, "time");
    }

    #[test]
    fn a_fifth_slot_is_not_kept() {
        let next = Prefs::default().merged(Patch {
            slots: Some((0..6).map(|i| format!("bot:{i}")).collect()),
            ..Patch::default()
        });
        assert_eq!(next.slots.len(), 4);
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let dir = std::env::temp_dir().join(format!("rma-island-prefs-{}", std::process::id()));
        let path = dir.join("island.json");
        assert_eq!(Prefs::load(Some(&path)), Prefs::default());
        let prefs = Prefs::default().merged(Patch {
            enabled: Some(true),
            folded_style: Some("usage".into()),
            compact_clock: Some(true),
            display: Some("cursor".into()),
            click_opens: Some(true),
            main_app: Some("app:codex".into()),
            slots: Some(vec!["app:claude".into()]),
            slot_colours: Some([("app:codex".to_owned(), "#FF8585".to_owned())].into()),
            usage_open: Some(vec!["codex".into()]),
            usage_compact: Some(true),
            usage_app: Some("codex".into()),
            usage_tray: Some(true),
            position: Some("bottom-right".into()),
            ..Patch::default()
        });
        prefs.save(&path).unwrap();
        prefs.save(&path).unwrap();
        assert_eq!(Prefs::load(Some(&path)), prefs);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
