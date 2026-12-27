//! Model connections on this machine: checking them, listing them, and the
//! ChatGPT plans that appear among them.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::Duration;

use openremote_cloud::https::Http;
use openremote_core::{AppState, AppUse, Connection, ConnectionKind, ConnectionView, WireFormat};

use crate::app::App;
use crate::supervisor::lock_recovering;

pub(crate) mod binding;
mod check;
mod detect;
pub(crate) mod listing;
mod plans;
pub(crate) mod routes;
pub(crate) mod sharing;
pub(crate) mod voice;

pub(crate) use plans::target as plan_target;

/// The Apps that can run on a connection.
const APPS: [(&str, &str); 6] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("kilo", "Kilo Code"),
    ("pi", "Pi Agent"),
    ("freehand", "Freehand"),
];
/// The other built-in Apps. Nothing RMA knows of points them at a model source.
const NOT_YET_APPS: [&str; 3] = ["grok", "agy", "muse"];
const NOT_YET: &str = "Not supported yet";
const NOT_TESTED: &str = "Not tested yet";
/// How often the background loop looks whether a day has passed.
const SHARING_BEAT: Duration = Duration::from_secs(60 * 60);

/// The part of the daemon's state that is not in the store.
pub(crate) struct Models {
    http: Http,
    checks: Arc<check::Checks>,
    pub(crate) sharing: Arc<sharing::Sharing>,
    plans: plans::Listed,
    /// When a server whose models nobody listed yet may be asked again.
    unchecked: StdMutex<HashMap<String, i64>>,
    /// One change at a time, so a repeated request finds the receipt of the
    /// first.
    changes: tokio::sync::Mutex<()>,
}

impl Models {
    pub(crate) fn open(data_dir: &Path) -> Self {
        Self {
            http: Http::new(),
            checks: Arc::default(),
            sharing: Arc::new(sharing::Sharing::open(data_dir)),
            plans: plans::Listed::default(),
            unchecked: StdMutex::default(),
            changes: tokio::sync::Mutex::default(),
        }
    }

    /// Reads the sharing file, if there is a ChatGPT connection to share.
    pub(crate) async fn refresh_sharing(&self, app: &App) {
        let used = lock_recovering(&app.store)
            .connections()
            .iter()
            .any(|connection| connection.kind == ConnectionKind::Chatgpt);
        if used && self.sharing.refresh(&self.http).await {
            app.notify_data_changed("connections", None);
        }
    }
}

/// Keeps the sharing state no more than a day old while the daemon runs.
pub(crate) fn start(app: &Arc<App>) {
    let app: Weak<App> = Arc::downgrade(app);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(SHARING_BEAT).await;
            let Some(app) = app.upgrade() else { return };
            app.models.refresh_sharing(&app).await;
        }
    });
}

fn app_name(id: &str) -> Option<&'static str> {
    APPS.into_iter()
        .find(|(known, _)| *known == id)
        .map(|(_, name)| name)
}

/// Where an App stands with a server whose tested model replied in these
/// formats, and used a tool in those marked true.
fn app_state(app: &str, chat: bool, replies: &check::Replies) -> (AppState, Option<String>) {
    let because = |state, reason: &str| (state, Some(reason.to_string()));
    if !chat {
        return because(AppState::Unsupported, "No chat models here");
    }
    // The formats the App speaks itself, then those RMA can translate for it.
    let every: &[WireFormat] = &[
        WireFormat::Messages,
        WireFormat::Responses,
        WireFormat::Chat,
    ];
    let (own, translated): (&[WireFormat], &[WireFormat]) = match app {
        "claude" => (&every[..1], &every[1..]),
        "codex" => (&every[1..2], &every[2..]),
        _ => (every, &[]),
    };
    let works = |formats: &[WireFormat]| {
        formats
            .iter()
            .any(|format| replies.get(format) == Some(&true))
    };
    if works(own) {
        return (AppState::Ready, None);
    }
    if works(translated) {
        return (AppState::Translated, None);
    }
    let reachable = own.iter().chain(translated);
    if !replies.is_empty() && !reachable.into_iter().any(|f| replies.contains_key(f)) {
        return because(
            AppState::Unsupported,
            "This server has no format this App can use",
        );
    }
    (AppState::Failed, None)
}

/// Records a check's result for every App. It turns no App of a saved
/// connection on or off: a key goes to no App the user did not choose.
fn set_app_states(
    apps: &mut BTreeMap<String, AppUse>,
    chat: bool,
    replies: &check::Replies,
    fresh: bool,
) {
    let known: Vec<String> = apps.keys().cloned().collect();
    let all = APPS.iter().map(|(id, _)| id.to_string()).chain(known);
    for id in all {
        // An App this list does not name (Grok, from an older endpoint) cannot
        // run on a connection, so its entry stays as it was.
        if app_name(&id).is_none() {
            continue;
        }
        let (state, reason) = app_state(&id, chat, replies);
        let used = apps.entry(id).or_insert_with(|| AppUse {
            enabled: fresh && state != AppState::Unsupported,
            ..AppUse::default()
        });
        used.state = state;
        used.reason = reason;
    }
}

/// The server could not be used at all.
fn fail_apps(apps: &mut BTreeMap<String, AppUse>, fresh: bool) {
    if fresh {
        for (id, _) in APPS {
            apps.entry(id.to_string()).or_insert_with(|| AppUse {
                enabled: true,
                ..AppUse::default()
            });
        }
    }
    for used in apps.values_mut() {
        if used.state != AppState::Unsupported {
            used.state = AppState::Failed;
            used.reason = None;
        }
    }
}

/// What a failed step means for an App.
fn failed_reason(step: Option<&str>, name: &str) -> String {
    match step {
        Some("reach") => format!("{name} isn't answering."),
        Some("key") => format!("{name} refused the key."),
        Some("models") => format!("{name} lists no models."),
        Some("reply") => format!("{name} didn't reply to a test message."),
        _ => "This model can chat but can't edit files.".to_string(),
    }
}

/// A server connection as the console sees it.
fn server_view(connection: &Connection) -> ConnectionView {
    let mut view = connection.view();
    for (id, _) in APPS {
        view.apps.entry(id.to_string()).or_default();
    }
    let step = view
        .last_check
        .as_ref()
        .and_then(|check| check.failed_step.as_deref());
    for used in view.apps.values_mut() {
        match used.state {
            AppState::Failed => used.reason = Some(failed_reason(step, &view.name)),
            AppState::Untested => used.reason = Some(NOT_TESTED.to_string()),
            _ => {}
        }
    }
    // A format the App speaks is not enough where it can't send the key.
    for (id, _) in APPS {
        if let (Some(used), Err(reason)) = (view.apps.get_mut(id), binding::route(id, connection)) {
            if used.state != AppState::Unsupported {
                used.state = AppState::Unsupported;
                used.reason = Some(reason);
            }
        }
    }
    refuse_other_apps(&mut view);
    view
}

fn refuse_other_apps(view: &mut ConnectionView) {
    for id in NOT_YET_APPS {
        let used = view.apps.entry(id.to_string()).or_default();
        used.state = AppState::Unsupported;
        used.reason = Some(NOT_YET.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(replies: &[(WireFormat, bool)]) -> Vec<(&'static str, AppState)> {
        let replies = replies.iter().copied().collect();
        APPS.into_iter()
            .map(|(id, _)| (id, app_state(id, true, &replies).0))
            .collect()
    }

    #[test]
    fn an_app_is_ready_only_in_a_format_it_speaks() {
        use AppState::{Failed, Ready, Translated, Unsupported};
        use WireFormat::{Chat, Messages, Responses};
        let of = |replies: &[(WireFormat, bool)]| {
            let states = states(replies);
            (states[0].1, states[1].1, states[2].1)
        };
        assert_eq!(of(&[(Messages, true)]), (Ready, Unsupported, Ready));
        assert_eq!(of(&[(Responses, true)]), (Translated, Ready, Ready));
        assert_eq!(of(&[(Chat, true)]), (Translated, Translated, Ready));
        assert_eq!(
            of(&[(Messages, true), (Chat, true)]),
            (Ready, Translated, Ready)
        );
        assert_eq!(of(&[(Chat, false)]), (Failed, Failed, Failed));
        assert_eq!(of(&[]), (Failed, Failed, Failed));
        // The App's own format works less well than another one.
        assert_eq!(of(&[(Messages, false), (Chat, true)]).0, Translated);
    }

    #[test]
    fn a_check_turns_no_app_of_a_saved_connection_on() {
        let mut apps = BTreeMap::from([(
            "claude".to_string(),
            AppUse {
                enabled: true,
                is_default: true,
                ..AppUse::default()
            },
        )]);
        let replies = BTreeMap::from([(WireFormat::Chat, true)]);
        set_app_states(&mut apps, true, &replies, false);
        assert!(apps["claude"].enabled && apps["claude"].is_default);
        assert_eq!(apps["claude"].state, AppState::Translated);
        assert!(!apps["opencode"].enabled);
        assert_eq!(apps["opencode"].state, AppState::Ready);

        let mut fresh = BTreeMap::new();
        set_app_states(&mut fresh, true, &replies, true);
        assert!(fresh.values().all(|used| used.enabled && !used.is_default));
        let mut voice = BTreeMap::new();
        set_app_states(&mut voice, false, &BTreeMap::new(), true);
        assert!(
            voice
                .values()
                .all(|used| !used.enabled && used.state == AppState::Unsupported)
        );
    }
}
