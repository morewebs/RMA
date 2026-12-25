//! What a chat's permission becomes in another App: when the chat goes on in
//! that App, and when it starts a worker on it. Apps share RMA's own modes,
//! so a choice made once holds wherever the other App has the same mode. It
//! never comes out as more than the user chose.

use openremote_core::Harness;
use openremote_core::model::{
    PERMISSION_ACCEPT_EDITS, PERMISSION_AUTO, PERMISSION_BYPASS, PERMISSION_MANUAL,
    PERMISSION_PLAN, PermissionWord, normalize_canonical_permission,
};

use super::team::{allows_less, latitude};

/// The shared mode a chat's word stands for: one of RMA's own, or the exact
/// spelling an App has for it. Codex's `never` and Claude Code's `dontAsk`
/// are not Bypass: they ask nothing and still refuse, so they stay out.
pub(super) fn shared_word(word: &str) -> Option<&'static str> {
    match word.trim() {
        PERMISSION_MANUAL | "default" => Some(PERMISSION_MANUAL),
        PERMISSION_ACCEPT_EDITS | "acceptEdits" => Some(PERMISSION_ACCEPT_EDITS),
        PERMISSION_PLAN => Some(PERMISSION_PLAN),
        PERMISSION_AUTO => Some(PERMISSION_AUTO),
        PERMISSION_BYPASS | "bypassPermissions" => Some(PERMISSION_BYPASS),
        _ => None,
    }
}

/// The shared mode one of an App's rows stands for. A plugin may name
/// `auto` what it describes as asking nothing: that is Bypass, not the Auto
/// where every command is reviewed (permission-modes.js reads it the same).
fn meaning(row: &PermissionWord, rows: &[PermissionWord]) -> Option<&'static str> {
    let said = normalize_canonical_permission(&row.word)?;
    if said != PERMISSION_AUTO {
        return Some(said);
    }
    let label = row.label.to_lowercase();
    let asks_nothing = [
        "bypass",
        "skip approval",
        "never ask",
        "without asking",
        "full access",
        "accepts all",
    ]
    .iter()
    .any(|words| label.contains(words));
    let has_bypass = rows
        .iter()
        .any(|other| normalize_canonical_permission(&other.word) == Some(PERMISSION_BYPASS));
    Some(if asks_nothing && !has_bypass {
        PERMISSION_BYPASS
    } else {
        said
    })
}

/// Modes of an App's own, such as Kilo Code's agents, say what it does and
/// not what it may do.
fn native(app: &Harness) -> bool {
    app.permission_modes.iter().any(|row| row.native)
}

/// The word that means in `to` what `had` meant in `from`. Where `to` lacks
/// that mode, the one that allows most of those that allow less. None when
/// nothing carries: `to` then runs with its own default.
pub(super) fn carried(had: Option<&str>, from: Option<&Harness>, to: &Harness) -> Option<String> {
    if from.is_some_and(native) || native(to) {
        return None;
    }
    let had = had?;
    // What the App's own row says comes first, as for a plugin's `auto`.
    let wanted = from
        .and_then(|app| {
            let row = app.permission_modes.iter().find(|row| row.word == had)?;
            meaning(row, &app.permission_modes)
        })
        .or_else(|| shared_word(had))?;
    let rows = &to.permission_modes;
    let meant = |row: &&PermissionWord| meaning(row, rows);
    rows.iter()
        .find(|row| meant(row) == Some(wanted))
        .or_else(|| {
            rows.iter()
                .filter(|row| meant(row).and_then(latitude) < latitude(wanted))
                .filter(|row| meant(row).is_some())
                .max_by_key(|row| meant(row).and_then(latitude))
        })
        .map(|row| row.word.clone())
}

/// The word a worker on `app` gets from the chat that starts it, when that
/// allows more than the App would by itself. Without it, a worker of a chat
/// that asks nothing stops to ask, in a chat nobody is looking at. A chat
/// that allows less leaves the App its default, as before.
pub(super) fn from_lead(
    had: Option<&str>,
    lead_app: Option<&Harness>,
    app: &Harness,
) -> Option<String> {
    let word = carried(had, lead_app, app)?;
    let meant = app
        .permission_modes
        .iter()
        .find(|row| row.word == word)
        .and_then(|row| meaning(row, &app.permission_modes))?;
    match app.default_permission.as_deref() {
        Some(default) => allows_less(Some(default), meant).then_some(word),
        None => Some(word),
    }
}

/// What the note of an App switch says of the permission, with a space
/// before it. Nothing where the chat had no choice to keep.
pub(super) fn note(
    had: Option<&str>,
    kept: Option<&str>,
    from: Option<&Harness>,
    to: &Harness,
) -> String {
    let Some(had) = had.filter(|_| !from.is_some_and(native)) else {
        return String::new();
    };
    let label = |app: Option<&Harness>, word: &str| {
        let shared = openremote_core::model::canonical_permission_modes(true);
        let own = app
            .map(|app| app.permission_modes.as_slice())
            .unwrap_or(&[]);
        let known = shared_word(word).unwrap_or(word);
        own.iter()
            .chain(&shared)
            .find(|row| row.word == word || row.word == known)
            .map_or_else(|| word.to_string(), |row| row.label.clone())
    };
    let before = label(from, had);
    match kept {
        Some(kept) => {
            let now = label(Some(to), kept);
            let means = |app: Option<&Harness>, word: &str| {
                app.and_then(|app| {
                    let row = app.permission_modes.iter().find(|row| row.word == word)?;
                    meaning(row, &app.permission_modes)
                })
                .or_else(|| shared_word(word))
            };
            if means(from, had) == means(Some(to), kept) {
                format!(" Permission stays on {now}.")
            } else {
                format!(" {} has no {before}, so permission is now {now}.", to.name)
            }
        }
        None if to.permission_modes.is_empty() => {
            format!(
                " {} has no permission modes, so {before} no longer applies.",
                to.name
            )
        }
        None => format!(" Permission goes from {before} to {}'s default.", to.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openremote_core::model::canonical_permission_modes;

    fn app(id: &str, rows: Vec<PermissionWord>, default: Option<&str>) -> Harness {
        let mut app: Harness = serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "available": true, "enabled": true
        }))
        .expect("an App row");
        app.permission_modes = rows;
        app.default_permission = default.map(Into::into);
        app
    }

    #[test]
    fn a_mode_both_apps_have_carries_and_never_grows() {
        let claude = app("claude", canonical_permission_modes(true), Some("manual"));
        let codex = app(
            "codex",
            canonical_permission_modes(true),
            Some("accept_edits"),
        );
        let opencode = app(
            "opencode",
            canonical_permission_modes(false),
            Some("manual"),
        );
        let pi = app("pi", Vec::new(), None);
        let kilo = app("kilo", vec![PermissionWord::native("plan", "Plan")], None);
        let plugin = app(
            "plugin",
            vec![
                PermissionWord::new("ask", "Ask first"),
                PermissionWord::new("auto", "Run without asking"),
            ],
            Some("ask"),
        );
        let to = |had: &str, app: &Harness| carried(Some(had), Some(&claude), app);

        for word in [
            "manual",
            "accept_edits",
            "plan",
            "auto",
            "bypass_permissions",
        ] {
            assert_eq!(to(word, &codex).as_deref(), Some(word));
        }
        assert_eq!(
            to("bypassPermissions", &codex).as_deref(),
            Some("bypass_permissions")
        );
        assert_eq!(to("acceptEdits", &codex).as_deref(), Some("accept_edits"));
        // Without that mode, the next one down.
        assert_eq!(to("auto", &opencode).as_deref(), Some("accept_edits"));
        assert_eq!(to("accept_edits", &plugin).as_deref(), Some("ask"));
        // A plugin's `auto` that asks nothing takes Bypass, and never Auto.
        assert_eq!(to("auto", &plugin).as_deref(), Some("ask"));
        assert_eq!(to("bypass_permissions", &plugin).as_deref(), Some("auto"));
        assert_eq!(
            carried(Some("auto"), Some(&plugin), &codex).as_deref(),
            Some("bypass_permissions")
        );
        // Words that ask nothing and still refuse are not Bypass.
        assert_eq!(carried(Some("never"), Some(&codex), &claude), None);
        assert_eq!(to("dontAsk", &codex), None);
        // Nothing to carry, or nowhere to carry it.
        assert_eq!(carried(None, Some(&claude), &codex), None);
        assert_eq!(to("plan", &plugin), None);
        assert_eq!(to("bypass_permissions", &pi), None);
        assert_eq!(to("plan", &kilo), None);
        assert_eq!(carried(Some("plan"), Some(&kilo), &codex), None);
    }

    #[test]
    fn a_worker_gets_its_leads_permission_only_where_that_allows_more() {
        let claude = app("claude", canonical_permission_modes(true), Some("manual"));
        let codex = app(
            "codex",
            canonical_permission_modes(true),
            Some("accept_edits"),
        );
        let worker = |had: Option<&str>| from_lead(had, Some(&claude), &codex);
        assert_eq!(
            worker(Some("bypass_permissions")).as_deref(),
            Some("bypass_permissions")
        );
        assert_eq!(worker(Some("auto")).as_deref(), Some("auto"));
        for less in [Some("accept_edits"), Some("manual"), Some("plan"), None] {
            assert_eq!(worker(less), None, "{less:?}");
        }
    }

    #[test]
    fn a_switch_says_what_became_of_the_permission() {
        let claude = app("Claude Code", canonical_permission_modes(true), None);
        let opencode = app("OpenCode", canonical_permission_modes(false), None);
        let pi = app("Pi", Vec::new(), None);
        let said = |had: Option<&str>, to: &Harness| {
            let kept = carried(had, Some(&claude), to);
            note(had, kept.as_deref(), Some(&claude), to)
        };
        assert_eq!(
            said(Some("bypassPermissions"), &opencode),
            " Permission stays on Bypass permissions."
        );
        assert_eq!(
            said(Some("auto"), &opencode),
            " OpenCode has no Auto, so permission is now Accept edits."
        );
        assert_eq!(
            said(Some("plan"), &pi),
            " Pi has no permission modes, so Plan no longer applies."
        );
        assert_eq!(said(None, &opencode), "");
    }
}
